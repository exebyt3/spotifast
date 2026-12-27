//! Check the DJ metadata path without an audio engine. With --suggestions
//! only fetch suggestions. A prompt requires an idle account and is never retried.
use std::time::Duration;

use anyhow::{Context as _, Result, ensure};
use futures_util::StreamExt;
use librespot_core::{
    Session, SessionConfig,
    cache::Cache,
    dealer::{
        manager::{BoxedStream, Reply, RequestReply},
        protocol::{Command, Message as DealerMessage},
    },
};
use librespot_protocol::{
    connect::{Cluster, MemberType, PutStateReason, PutStateRequest},
    context::Context,
    player::ProvidedTrack,
};
use protobuf::Message;
use spotifast::{
    credentials::{Grant, Slot, Store},
    dj::{self, interaction},
};
use tokio::sync::broadcast;

async fn register(session: &Session) -> Result<BoxedStream<RequestReply>> {
    let mut ids =
        session
            .dealer()
            .listen_for("hm://pusher/v1/connections/", |msg: DealerMessage| {
                Ok(msg
                    .headers
                    .get("Spotify-Connection-Id")
                    .cloned()
                    .unwrap_or_default())
            })?;
    let commands = session
        .dealer()
        .handle_for("hm://connect-state/v1/player/command")?;
    session.dealer().start().await?;
    let id = tokio::time::timeout(Duration::from_secs(12), ids.next())
        .await?
        .context("No connection")??;
    ensure!(!id.is_empty());
    session.set_connection_id(&id);
    Ok(commands)
}

async fn prepare(session: &Session) -> Result<Cluster> {
    let mut req = PutStateRequest::new();
    req.member_type = MemberType::CONNECT_STATE.into();
    req.put_state_reason = PutStateReason::NEW_DEVICE.into();
    let dev = req.device.mut_or_insert_default();
    let info = dev.device_info.mut_or_insert_default();
    info.name = "SpotiFast DJ metadata check".into();
    info.device_id = session.device_id().into();
    info.client_id = session.client_id();
    info.device_type =
        protobuf::EnumOrUnknown::new(librespot_core::config::DeviceType::Computer.into());
    info.can_play = true;
    info.spirc_version = librespot_core::version::SPOTIFY_SPIRC_VERSION.into();
    info.device_software_version = librespot_core::version::SEMVER.into();
    let caps = info.capabilities.mut_or_insert_default();
    caps.can_be_player = true;
    caps.is_observable = true;
    caps.is_controllable = true;
    caps.command_acks = true;
    caps.supports_command_request = true;
    caps.supports_dj = true;
    caps.supports_gzip_pushes = true;
    caps.supports_playlist_v2 = true;
    caps.gaia_eq_connect_id = true;
    caps.disable_volume = true;
    caps.needs_full_player_state = true;
    caps.supported_types = vec!["audio/track".into()];
    dev.player_state.mut_or_insert_default().session_id = session.session_id();
    let bytes = session.spclient().put_connect_state_request(&req).await?;
    let initial = Cluster::parse_from_bytes(&bytes)?;
    ensure!(
        initial.active_device_id.is_empty() || initial.active_device_id == session.device_id(),
        "Another Spotify device is active. No prompt sent."
    );
    let mut show = dj::Programme::default();
    let context = loop {
        let answer = dj::read(session, show.cursor.path()).await?;
        let page = show.accept(answer)?;
        println!(
            "DJ page: {} tracks, continuation: {}",
            page.tracks.len(),
            show.cursor.path().is_some()
        );
        if !page.tracks.is_empty() {
            break dj::context(page);
        }
        if show.cursor.path().is_none() {
            // Some sessions only return songs for ordinary resolution.
            let existing = interaction::programme(session).await?;
            if existing.pages.iter().any(|page| !page.tracks.is_empty()) {
                break existing;
            }
        }
    };
    let song = context
        .pages
        .iter()
        .flat_map(|p| &p.tracks)
        .rev()
        .find(|t| t.uri().starts_with("spotify:track:"))
        .context("No DJ set")?;
    println!(
        "Active track has segment: {}. Interactivity enabled: {:?}",
        song.metadata.contains_key("segment"),
        context.metadata.get("dj.interactivity_enabled")
    );
    let state = req
        .device
        .mut_or_insert_default()
        .player_state
        .mut_or_insert_default();
    state.context_uri = dj::URI.into();
    state.context_url = context.url.clone().unwrap_or_default();
    state.context_metadata = context.metadata.clone();
    state.track = Some(ProvidedTrack {
        uri: song.uri().into(),
        metadata: song.metadata.clone(),
        provider: "context".into(),
        ..Default::default()
    })
    .into();
    // Connect's Paused state has both flags set; see ConnectState::set_status.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_millis() as u64;
    state.is_playing = true;
    state.timestamp = now as i64;
    state.is_paused = true;
    state.signals = vec!["prompt".into(), "jump".into()];
    req.put_state_reason = PutStateReason::PLAYER_STATE_CHANGED.into();
    req.client_side_timestamp = now;
    req.started_playing_at = now;
    req.is_active = true;
    let bytes = session.spclient().put_connect_state_request(&req).await?;
    let cluster = Cluster::parse_from_bytes(&bytes)?;
    ensure!(
        cluster.active_device_id == session.device_id(),
        "No active test receiver. No prompt sent."
    );
    ensure!(
        cluster.player_state.context_uri == dj::URI,
        "No DJ context. No prompt sent."
    );
    println!(
        "Test DJ connected, paused. No audio engine. Session matches: {}, segment reported: {}",
        cluster.player_state.session_id == session.session_id(),
        cluster.player_state.track.metadata.contains_key("segment")
    );
    tokio::time::sleep(Duration::from_secs(2)).await;
    Ok(cluster)
}

async fn listen(mut commands: BoxedStream<RequestReply>, sender: broadcast::Sender<Context>) {
    while let Some((request, reply)) = commands.next().await {
        let ctx = match request.command {
            Command::Play(play) => play.context,
            Command::UpdateContext(update) => update.context,
            _ => {
                println!("Other Connect command");
                let _ = reply.send(Reply::Failure);
                continue;
            }
        };
        if ctx.uri() != dj::URI {
            println!(
                "Other context, interactive: {}",
                ctx.metadata.contains_key("interactivity_response")
            );
            let _ = reply.send(Reply::Failure);
            continue;
        }
        let _ = reply.send(Reply::Success);
        println!(
            "DJ Connect response: {:?}, {} pages",
            ctx.metadata.get("interactivity_response"),
            ctx.pages.len()
        );
        let _ = sender.send(ctx);
    }
}

async fn run() -> Result<()> {
    let Some(prompt) = std::env::args().nth(1) else {
        return Ok(());
    };
    let dirs = spotifast::paths::AppDirs::discover().dirs;
    let store = Store::new(dirs);
    let Some(Grant::Playback(grant)) = store.lease(Slot::Playback).load().await?.grant else {
        anyhow::bail!("Enable playback in SpotiFast first")
    };
    let cache = Cache::new::<&std::path::Path>(None, None, None, None)?.with_memory_credentials();
    let session = Session::new(SessionConfig::default(), Some(cache));
    session.connect(grant, false).await?;
    let proxy = Default::default();
    if prompt == "--suggestions" {
        let ideas = interaction::suggestions(&session, &proxy, None).await?;
        println!("{} Spotify DJ suggestions", ideas.len());
        ensure!(!ideas.is_empty());
        return Ok(());
    }
    let commands = register(&session).await?;
    let (sender, replies) = broadcast::channel(8);
    let listener = tokio::spawn(listen(commands, sender));
    let result = tokio::time::timeout(Duration::from_secs(55), async {
        let current = prepare(&session).await?;
        let suggested = prompt == "--first-suggestion";
        let words = if suggested {
            interaction::suggestions(
                &session,
                &proxy,
                Some(current.player_state.track.uri.as_str()),
            )
            .await?
            .into_iter()
            .next()
            .context("No suggestions")?
        } else {
            prompt
        };
        let selection =
            interaction::request(&session, &proxy, &words, Some(&current), replies, suggested)
                .await?;
        println!(
            "Confirmed new DJ request: {} tracks. {}",
            selection.answer.track_uris().len(),
            selection.text
        );
        Ok::<(), anyhow::Error>(())
    })
    .await;
    let _ = session.spclient().delete_connect_state_request().await;
    listener.abort();
    session.dealer().close().await;
    result?
}
fn main() -> Result<()> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(run())
}
