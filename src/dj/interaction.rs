//! Spotify DJ Interaction Manager. A successful POST acknowledges the prompt,
//! it does not carry the songs. Read the updated DJ programme separately.
use librespot_protocol::{context::Context, context_track::ContextTrack};
use std::collections::HashSet;
use std::time::Duration;
use tokio::sync::broadcast;

use anyhow::{Context as _, Result, ensure};
use librespot_core::Session;
use librespot_protocol::connect::Cluster;
use protobuf::{CodedInputStream, CodedOutputStream};

use super::Answer;
use crate::settings::ProxyConfig;

const MANAGER: &str = "https://exp.wg.spotify.com/dj-interaction-manager/spotify.dj.interactionmanager.v0.DJInteractionManagerService";

pub struct Selection {
    pub text: String,
    pub answer: Answer,
    pub(crate) details: Vec<crate::api::models::Track>,
}

/// ResolveInteractiveContextRequest, spotify.dj.interactionmanager.v0.
/// REQUEST_PROMPT is the default reason. Field 8 is the input type (TEXT).
fn encode(
    prompt: &str,
    suggested: bool,
    session_id: &str,
    device_id: &str,
    current: Option<&Cluster>,
) -> Result<Vec<u8>> {
    ensure!(
        !prompt.trim().is_empty() && prompt.chars().count() <= 200,
        "Spotify DJ: enter 1–200 characters"
    );
    let mut body = Vec::new();
    let mut output = CodedOutputStream::vec(&mut body);
    output.write_string(1, prompt)?;
    output.write_string(2, session_id)?;
    output.write_string(3, device_id)?;
    if let Some(cluster) = current
        && let Some(uri) = crate::connect_state::current_uri(cluster)
    {
        if let Some(segment) = cluster.player_state.track.metadata.get("segment") {
            output.write_string(4, segment)?;
        }
        output.write_string(7, uri)?;
    }
    output.write_enum(8, if suggested { 3 } else { 2 })?;
    output.flush()?;
    drop(output);
    Ok(body)
}

fn acknowledge(bytes: &[u8]) -> Result<()> {
    let mut input = CodedInputStream::from_bytes(bytes);
    let mut status = String::new();
    let mut reason = String::new();
    while let Some(tag) = input.read_raw_tag_or_eof()? {
        match tag {
            10 => status = input.read_string()?,
            18 => reason = input.read_string()?,
            _ => protobuf::rt::skip_field_for_tag(tag, &mut input)?,
        }
    }
    ensure!(!status.is_empty(), "Spotify DJ: missing acknowledgement");
    ensure!(status == "OK", "Spotify DJ: {status:.60} {reason:.200}");
    Ok(())
}

async fn post(
    session: &Session,
    proxy: &ProxyConfig,
    method: &str,
    body: Vec<u8>,
) -> Result<Vec<u8>> {
    let client = crate::http::build_collection_client(proxy).map_err(anyhow::Error::msg)?;
    let login = session
        .login5()
        .auth_token()
        .await
        .context("Spotify DJ: sign in again")?;
    let mut response = client
        .post(format!("{MANAGER}/{method}"))
        .bearer_auth(&login.access_token)
        .header("client-token", session.spclient().client_token().await?)
        .header("Content-Type", "application/x-protobuf")
        .body(body)
        .send()
        .await
        .context("Spotify DJ: connection failed")?;
    ensure!(
        response.status().is_success(),
        "Spotify DJ: {}",
        response.status()
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len() + chunk.len() <= 65536,
            "Spotify DJ: oversized acknowledgement"
        );
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// The suggestions belong to the playback account and come directly from DJ.
pub async fn suggestions(
    session: &Session,
    proxy: &ProxyConfig,
    uri: Option<&str>,
) -> Result<Vec<String>> {
    let mut body = Vec::new();
    {
        let mut output = CodedOutputStream::vec(&mut body);
        if let Some(uri) = uri {
            output.write_string(3, uri)?;
        } else {
            output.write_bool(1, true)?;
        }
        output.flush()?;
    }
    let bytes = post(session, proxy, "GetSuggestedPrompts", body).await?;
    let mut input = CodedInputStream::from_bytes(&bytes);
    let mut prompts = Vec::new();
    while let Some(tag) = input.read_raw_tag_or_eof()? {
        if tag == 10 {
            let prompt = input.read_string()?;
            if !prompt.trim().is_empty() && prompt.chars().count() <= 200 {
                prompts.push(prompt);
            }
        } else {
            protobuf::rt::skip_field_for_tag(tag, &mut input)?;
        }
    }
    Ok(prompts)
}

fn spoken(speech: &str) -> String {
    crate::util::strip_html(speech)
        .split_whitespace()
        .filter(|s| *s != ".")
        .collect::<Vec<_>>()
        .join(" ")
}

// A fresh everyday DJ segment is not the answer to a text prompt. An
// acknowledgement may even precede the regular segment *and* the requested one.
fn ticket(track: &ContextTrack) -> Option<&str> {
    track
        .metadata
        .get("idj_request_id")
        .map(String::as_str)
        .filter(|id| !id.is_empty())
}

fn requests(context: &Context) -> HashSet<String> {
    context
        .pages
        .iter()
        .flat_map(|p| &p.tracks)
        .filter_map(ticket)
        .map(str::to_owned)
        .collect()
}

fn response(mut context: Context, previous: &HashSet<String>) -> Option<Selection> {
    if context
        .metadata
        .get("interactivity_response")
        .is_some_and(|phase| phase == "acknowledge")
    {
        return None;
    }
    let mut ids = requests(&context);
    ids.retain(|id| !previous.contains(id));
    if ids.len() != 1 {
        return None;
    }
    let id = ids.into_iter().next()?;
    let mut answer = Answer::default();
    let mut text = String::new();
    for mut page in context.pages.drain(..) {
        page.tracks
            .retain(|track| ticket(track) == Some(id.as_str()));
        if text.is_empty()
            && let Some(speech) = page
                .tracks
                .iter()
                .find_map(|track| track.metadata.get("narration.intro.ssml"))
        {
            text = spoken(speech);
        }
        answer.push(page);
    }
    if answer.segments.is_empty() {
        return None;
    }
    Some(Selection {
        text,
        answer,
        details: Vec::new(),
    })
}

pub async fn programme(session: &Session) -> Result<Context> {
    let bytes = session
        .spclient()
        .get_lexicon_page(&super::context_path())
        .await
        .context("Spotify DJ: could not read the programme")?;
    super::decode_programme(&bytes)
}

/// Register the listener before posting: the first Play can arrive before HTTP returns.
pub async fn request(
    session: &Session,
    proxy: &ProxyConfig,
    prompt: &str,
    current: &Cluster,
    mut replies: broadcast::Receiver<Context>,
    suggested: bool,
) -> Result<Selection> {
    ensure!(
        current.active_device_id == session.device_id()
            && current.player_state.context_uri == super::URI
            && current.player_state.track.metadata.contains_key("segment")
            && crate::connect_state::current_uri(current).is_some(),
        "Spotify DJ: inactive context"
    );
    let body = encode(
        prompt,
        suggested,
        &session.session_id(),
        session.device_id(),
        Some(current),
    )?;
    let mut previous = requests(&programme(session).await?);
    // Connect can carry the last answer even after Lexicon has dropped it.
    for track in
        std::iter::once(&*current.player_state.track).chain(&current.player_state.next_tracks)
    {
        if let Some(id) = track.metadata.get("idj_request_id") {
            previous.insert(id.clone());
        }
    }
    let bytes = post(session, proxy, "ResolveInteractiveContext", body).await?;
    acknowledge(&bytes)?;
    let wait = async {
        let mut speech = String::new();
        let mut delay = tokio::time::interval_at(
            tokio::time::Instant::now() + Duration::from_secs(2),
            Duration::from_secs(4),
        );
        delay.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            let context = tokio::select! {
                event=replies.recv()=>event.context("Spotify DJ: player disconnected")?,
                // Some Connect versions only push the acknowledgement, then
                // append idj_request_id rows to the existing Lexicon session.
                _=delay.tick()=>programme(session).await?,
            };
            if context.metadata.contains_key("interactivity_response")
                && let Some(s) = context.metadata.get("narration.welcome.ssml")
            {
                speech = spoken(s);
            }
            if let Some(mut selection) = response(context, &previous) {
                if !speech.is_empty() {
                    selection.text = speech;
                }
                return Ok::<_, anyhow::Error>(selection);
            }
        }
    };
    let mut selection = tokio::time::timeout(Duration::from_secs(30), wait)
        .await
        .context("Spotify DJ: no new request set received.")??;
    selection.details = selection.answer.recording_ids(session).await;
    Ok(selection)
}

#[cfg(test)]
mod tests {
    use super::*;
    use protobuf::Message;
    #[test]
    fn original_text_survives_the_protobuf_request() {
        let prompt = "  что-нибудь спокойное? For work 😎  ";
        let bytes = encode(prompt, false, "session", "device", None).unwrap();
        let mut reader = CodedInputStream::from_bytes(&bytes);
        assert_eq!(reader.read_raw_tag_or_eof().unwrap(), Some(10));
        assert_eq!(reader.read_string().unwrap(), prompt);
        assert!(bytes.ends_with(&[64, 2]));
        assert!(
            encode(prompt, true, "s", "d", None)
                .unwrap()
                .ends_with(&[64, 3])
        );
        assert!(encode(" ", false, "s", "d", None).is_err());
    }
    #[test]
    fn an_acknowledgement_is_not_a_selection() {
        assert!(acknowledge(b"\x0a\x02OK\x12\x0bno response").is_ok());
        assert!(acknowledge(b"\x0a\x02NO").is_err());
        assert!(acknowledge(b"").is_err());
        assert!(acknowledge(b"\x0a\x10OK").is_err());
        let json = serde_json::json!({"pages":[{"tracks":[
            {"uri":"spotify:track:0VjIjW4GlUZAMYd2vXMi3b", "metadata":{"idj_request_id":"old"}},
            {"uri":"spotify:track:4uLU6hMCjMI75M1A2tKUQC", "metadata":{"segment":"ordinary","narration.intro.ssml":"Not a reply"}}
        ]}]});
        let mut context =
            super::super::decode_programme(&serde_json::to_vec(&json).unwrap()).unwrap();
        let previous = requests(&context);
        assert!(response(context.clone(), &previous).is_none());
        context.pages[0].tracks.push(ContextTrack {
            uri: Some("spotify:track:11dFghVXANMlKmJXsNCbNl".into()),
            metadata: [
                ("idj_request_id".into(), "new".into()),
                (
                    "narration.intro.ssml".into(),
                    "<speak>Jazz &amp; <entity>piano</entity>.</speak>".into(),
                ),
            ]
            .into(),
            ..Default::default()
        });
        context
            .metadata
            .insert("interactivity_response".into(), "acknowledge".into());
        assert!(response(context.clone(), &previous).is_none());
        context
            .metadata
            .insert("interactivity_response".into(), "play".into());
        let bytes = context.write_to_bytes().unwrap();
        let selection =
            response(super::super::decode_programme(&bytes).unwrap(), &previous).unwrap();
        assert_eq!(selection.text, "Jazz & piano.");
        assert_eq!(
            selection.answer.track_uris(),
            ["spotify:track:11dFghVXANMlKmJXsNCbNl"]
        );
        assert!(
            !selection.answer.segments[0][0]
                .metadata
                .contains_key("narration.intro.ssml")
        );
        let mut track = context.pages[0].tracks[2].clone();
        track
            .metadata
            .insert("idj_request_id".into(), "other".into());
        context.pages[0].tracks.push(track);
        assert!(response(context, &previous).is_none());
    }
}
