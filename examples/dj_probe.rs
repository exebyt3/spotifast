//! Metadata-only Spotify DJ diagnostic. No audio engine or Connect transport.
//! No message is sent without an explicit command-line argument.
use anyhow::{Result, ensure};
use librespot_core::{Session, SessionConfig, cache::Cache};
use librespot_protocol::{context::Context, context_track::ContextTrack};
use protobuf::{CodedInputStream, CodedOutputStream, Message};
use spotifast::credentials::{Grant, Slot, Store};
use std::collections::BTreeSet;
use std::time::Duration;
const ROOT: &str = "/lexicon-session-provider/context-resolve/v2/session?contextUri=spotify:playlist:37i9dQZF1EYkqdzj48dyYq";
const METHOD: &str = "https://exp.wg.spotify.com/dj-interaction-manager/spotify.dj.interactionmanager.v0.DJInteractionManagerService/ResolveInteractiveContext";
async fn read(session: &Session) -> Result<Vec<ContextTrack>> {
    let bytes = session.spclient().get_lexicon_page(ROOT).await?;
    if bytes.trim_ascii_start().starts_with(b"{") {
        let data: serde_json::Value = serde_json::from_slice(&bytes)?;
        describe(
            "context",
            &serde_json::from_value(data["metadata"].clone()).unwrap_or_default(),
        );
        let mut rows = Vec::new();
        for page in data["pages"].as_array().into_iter().flatten() {
            for track in page["tracks"].as_array().into_iter().flatten() {
                rows.push(ContextTrack {
                    uri: track["uri"].as_str().map(str::to_owned),
                    metadata: serde_json::from_value(track["metadata"].clone()).unwrap_or_default(),
                    ..Default::default()
                });
            }
        }
        return Ok(rows);
    }
    let ctx = Context::parse_from_bytes(&bytes)?;
    describe("context", &ctx.metadata);
    Ok(ctx.pages.into_iter().flat_map(|p| p.tracks).collect())
}
fn describe(kind: &str, metadata: &std::collections::HashMap<String, String>) {
    println!("{kind} keys={:?}", metadata.keys().collect::<BTreeSet<_>>());
    for key in [
        "segment",
        "agentic_product_type",
        "interactivity_response",
        "narration.intro.ssml",
        "narration.welcome.ssml",
        "lexicon_set_type",
        "station_title",
        "station_subtitle",
    ] {
        if let Some(value) = metadata.get(key) {
            println!("{key}: {value:.300}");
        }
    }
}
fn describe_rows(rows: &[ContextTrack]) {
    let mut last = None;
    for row in rows {
        let current = row.metadata.get("segment");
        if current != last || row.metadata.contains_key("narration.intro.ssml") || last.is_none() {
            describe("segment", &row.metadata)
        }
        last = current;
    }
}
fn main() -> Result<()> {
    let Some(prompt) = std::env::args().nth(1) else {
        return Ok(());
    };
    let client = spotifast::http::Http::default()
        .client()
        .map_err(anyhow::Error::msg)?;
    let dirs = spotifast::paths::AppDirs::discover().dirs;
    let cache = Cache::new::<&std::path::Path>(None, None, None, None)?.with_memory_credentials();
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let store = Store::new(dirs);
            let Some(Grant::Playback(grant)) = store.lease(Slot::Playback).load().await?.grant
            else {
                anyhow::bail!("Enable playback in SpotiFast first")
            };
            let session = Session::new(SessionConfig::default(), Some(cache));
            session.connect(grant, false).await?;
            let before = read(&session).await?;
            let known = before
                .iter()
                .filter_map(|t| t.metadata.get("idj_request_id").cloned())
                .collect::<BTreeSet<_>>();
            println!(
                "Spotify DJ available. Baseline tracks={} requests={}",
                before.len(),
                known.len()
            );
            describe_rows(&before);
            if prompt == "--read" {
                return Ok(());
            }
            let mut body = Vec::new();
            {
                let mut out = CodedOutputStream::vec(&mut body);
                out.write_string(1, &prompt)?;
                out.write_string(2, &session.session_id())?;
                out.write_string(3, session.device_id())?;
                if std::env::args().nth(2).as_deref() == Some("current")
                    && let Some(track) = before.last()
                {
                    if let Some(seg) = track.metadata.get("segment") {
                        out.write_string(4, seg)?;
                    }
                    out.write_string(7, track.uri())?;
                }
                out.write_enum(8, 2)?;
                out.flush()?;
            }
            let login = session.login5().auth_token().await?;
            let result = client
                .post(METHOD)
                .bearer_auth(&login.access_token)
                .header("client-token", session.spclient().client_token().await?)
                .header("Content-Type", "application/x-protobuf")
                .body(body)
                .send()
                .await?;
            println!("DJ interaction HTTP {}", result.status());
            let raw = result.error_for_status()?.bytes().await?;
            let mut input = CodedInputStream::from_bytes(&raw);
            let mut status = String::new();
            let mut info = String::new();
            while let Some(tag) = input.read_raw_tag_or_eof()? {
                match tag {
                    10 => status = input.read_string()?,
                    18 => info = input.read_string()?,
                    _ => protobuf::rt::skip_field_for_tag(tag, &mut input)?,
                }
            }
            println!("DJ status={status:.64} message={info:.160}");
            ensure!(status == "OK", "DJ did not accept the request");
            for n in 1..=5 {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let after = read(&session).await?;
                let rows: Vec<_> = after
                    .iter()
                    .filter(|t| {
                        t.metadata
                            .get("idj_request_id")
                            .is_some_and(|id| !id.is_empty() && !known.contains(id))
                    })
                    .collect();
                if n == 1 || n % 5 == 0 {
                    println!(
                        "After {} s: {} total tracks, {} new requested rows",
                        n * 2,
                        after.len(),
                        rows.len()
                    )
                }
                if n == 1 || n == 5 {
                    describe_rows(&after);
                }
                if let Some(first) = rows.first() {
                    println!(
                        "Fresh ID, {} requested tracks, metadata keys: {:?}",
                        rows.len(),
                        first.metadata.keys().collect::<BTreeSet<_>>()
                    );
                    for key in [
                        "narration.intro.ssml",
                        "narration.welcome.ssml",
                        "station_title",
                        "station_subtitle",
                        "idj_prompt",
                    ] {
                        if let Some(text) = first.metadata.get(key) {
                            println!("{key}: {text:.300}");
                        }
                    }
                    return Ok(());
                }
            }
            anyhow::bail!("No fresh DJ segment")
        })
}
