//! Spotify's DJ is a programme of segments, not a playlist. Interactive
//! resolution starts a programme; plain resolution replays its accumulated
//! pages. Only the server chooses the music and the order within a segment.

pub(crate) mod chat;
pub mod interaction;

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use anyhow::{Result, ensure};
use librespot_core::{Session, SpotifyUri};
use librespot_protocol::{
    context::Context, context_page::ContextPage, context_track::ContextTrack,
};
use protobuf::Message as _;
use serde::{Deserialize, Serialize};

use crate::api::models::{PlayableItem, Queue, Track};

pub const URI: &str = "spotify:playlist:37i9dQZF1EYkqdzj48dyYq";
const ROOT: &str = "/lexicon-session-provider/context-resolve/v2/session";
// With Spotify's usual five-track segments this keeps two upcoming sets
// behind the playing one. There is no limit on the length of the show.
pub const LOW_WATER: usize = 10;
const RECENT: usize = 200;
const MAX_STALLED_PAGES: usize = 4;
const DETAILS_TIMEOUT: Duration = Duration::from_secs(3);

fn context_path() -> String {
    format!("{ROOT}?contextUri={URI}")
}

fn continuation(url: &str) -> Option<String> {
    let path = url.strip_prefix("hm:/")?;
    let suffix = path.strip_prefix(ROOT)?;
    (suffix.starts_with('/') && !suffix.contains("..") && !suffix.contains('#'))
        .then(|| path.to_owned())
}

#[derive(Default)]
pub struct Cursor {
    next: Option<String>,
    expires: Option<Instant>,
    visited: VecDeque<String>,
    stalled: usize,
    restarted: bool,
}

impl Cursor {
    pub fn path(&self) -> Option<String> {
        if self.expires.is_some_and(|at| Instant::now() >= at) {
            return None;
        }
        self.next.clone()
    }

    fn advance(&mut self, answer: &Answer, added: bool) -> Result<()> {
        if self.path().is_none() {
            self.visited.clear();
            self.expires = answer.ttl.and_then(|ttl| Instant::now().checked_add(ttl));
        }
        self.next = answer
            .next
            .clone()
            .filter(|path| !self.visited.contains(path));
        if let Some(path) = self.next.as_ref() {
            self.visited.push_back(path.clone());
            if self.visited.len() > MAX_STALLED_PAGES {
                self.visited.pop_front();
            }
        }
        if added {
            self.stalled = 0;
            self.restarted = false;
        } else {
            self.stalled += 1;
            if self.next.is_none() || self.stalled >= MAX_STALLED_PAGES {
                ensure!(!self.restarted, "DJ did not supply another segment");
                *self = Self {
                    restarted: true,
                    ..Default::default()
                };
            }
        }
        Ok(())
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub struct Recording {
    uri: String,
    isrc: Option<String>,
}

pub type History = VecDeque<Recording>;

/// Separate reservations from actual plays. Abandoning a show must not
/// ban every track buffered for later. Even a jump skips unplayed rows.
#[derive(Default)]
pub struct Programme {
    pub cursor: Cursor,
    pub history: History,
    reserved: HashMap<String, Option<String>>,
    recordings: HashSet<String>,
}

impl Programme {
    pub fn started(&mut self, uri: String) -> bool {
        let Some(isrc) = self.reserved.get(&uri) else {
            return false;
        };
        if self.history.back().is_some_and(|track| track.uri == uri) {
            return false;
        }
        self.history.push_back(Recording {
            uri,
            isrc: isrc.clone(),
        });
        while self.history.len() > RECENT {
            self.history.pop_front();
        }
        true
    }

    pub fn accept(&mut self, mut answer: Answer) -> Result<ContextPage> {
        let mut page = ContextPage::new();
        for segment in std::mem::take(&mut answer.segments) {
            self.add_segment(segment, &answer.isrcs, &mut page);
        }
        self.cursor.advance(&answer, !page.tracks.is_empty())?;
        Ok(page)
    }

    fn add_segment(
        &mut self,
        segment: Vec<ContextTrack>,
        isrcs: &HashMap<String, String>,
        page: &mut ContextPage,
    ) {
        let mut first = true;
        for mut track in segment {
            let uri = track.uri();
            let isrc = isrcs.get(uri);
            if self.reserved.contains_key(uri)
                || isrc.is_some_and(|code| self.recordings.contains(code))
                || self
                    .history
                    .iter()
                    .any(|old| old.uri == uri || (isrc.is_some() && old.isrc.as_ref() == isrc))
            {
                continue;
            }
            self.reserved.insert(uri.to_owned(), isrc.cloned());
            if let Some(code) = isrc {
                self.recordings.insert(code.clone());
            }
            if first {
                // The original target may already have played yesterday.
                track
                    .metadata
                    .insert("dj.jump_target".into(), "true".into());
                first = false;
            }
            page.tracks.push(track);
        }
    }
}

#[derive(Default)]
pub struct Answer {
    segments: Vec<Vec<ContextTrack>>,
    next: Option<String>,
    ttl: Option<Duration>,
    isrcs: HashMap<String, String>,
}

impl Answer {
    pub fn track_uris(&self) -> Vec<String> {
        self.segments
            .iter()
            .flatten()
            .map(|t| t.uri().to_owned())
            .collect()
    }

    fn push(&mut self, page: ContextPage) {
        self.next = page.next_page_url.as_deref().and_then(continuation);
        let mut segment = Vec::new();
        let mut previous = None;
        for mut track in page.tracks {
            if !matches!(
                SpotifyUri::from_uri(track.uri()),
                Ok(SpotifyUri::Track { .. })
            ) {
                continue;
            }
            // Forward Spotify's attribution and direction, not voice scripts
            // or expiring URLs, to the Connect player.
            track.metadata.retain(|key, _| {
                matches!(
                    key.as_str(),
                    "segment"
                        | "idj_request_id"
                        | "source.components"
                        | "source.seed_artist_uri"
                        | "decision_id"
                        | "custom_reporting_attribution"
                        | "station_title"
                        | "station_subtitle"
                        | "agentic_product_type"
                        | "dj.jump_target"
                )
            });
            let id = track.metadata.get("segment").cloned();
            let jump = track
                .metadata
                .get("dj.jump_target")
                .is_some_and(|s| s == "true");
            if !segment.is_empty() && (jump || (id.is_some() && id != previous)) {
                self.segments.push(std::mem::take(&mut segment));
            }
            previous = id;
            segment.push(track);
        }
        if !segment.is_empty() {
            self.segments.push(segment);
        }
    }

    async fn recording_ids(&mut self, session: &Session) -> Vec<Track> {
        let mut queue = Queue {
            queue: self
                .segments
                .iter()
                .flatten()
                .map(|t| {
                    PlayableItem::Track(Track {
                        uri: t.uri().to_string(),
                        ..Default::default()
                    })
                })
                .collect(),
            ..Default::default()
        };
        if queue.queue.is_empty() {
            return Vec::new();
        }
        // A missing catalogue answer must not block a playable DJ segment.
        if tokio::time::timeout(
            DETAILS_TIMEOUT,
            crate::session_reads::fill_details(session, &mut queue),
        )
        .await
        .is_err()
        {
            return Vec::new();
        }
        let mut details = Vec::new();
        for item in queue.queue {
            if let PlayableItem::Track(track) = item {
                if let Some(code) = track.external_ids.isrc.as_ref().filter(|s| !s.is_empty()) {
                    self.isrcs.insert(track.uri.clone(), code.clone());
                }
                if !track.name.is_empty() {
                    details.push(track);
                }
            }
        }
        details
    }
}

fn json_page(value: &serde_json::Value) -> ContextPage {
    let mut page = ContextPage::new();
    page.next_page_url = value["next_page_url"]
        .as_str()
        .or_else(|| value["nextPageUrl"].as_str())
        .map(str::to_owned);
    for row in value["tracks"].as_array().into_iter().flatten() {
        let Some(uri) = row["uri"].as_str() else {
            continue;
        };
        page.tracks.push(ContextTrack {
            uri: Some(uri.to_owned()),
            uid: row["uid"].as_str().map(str::to_owned),
            metadata: row["metadata"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect(),
            ..Default::default()
        });
    }
    page
}

fn lifetime(now: &str, expires: &str) -> Option<Duration> {
    let seconds = expires.parse::<jiff::Timestamp>().ok()?.as_second()
        - now.parse::<jiff::Timestamp>().ok()?.as_second();
    Some(Duration::from_secs(seconds.max(0) as u64))
}

fn decode_programme(bytes: &[u8]) -> Result<Context> {
    if !bytes.trim_ascii_start().starts_with(b"{") {
        return Ok(Context::parse_from_bytes(bytes)?);
    }
    let data: serde_json::Value = serde_json::from_slice(bytes)?;
    let mut context = Context::new();
    context.metadata = data["metadata"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
        .collect();
    context.pages = match data["pages"].as_array() {
        Some(pages) => pages.iter().map(json_page).collect(),
        None => vec![json_page(&data)],
    };
    Ok(context)
}

fn decode(bytes: &[u8], root: bool) -> Result<Answer> {
    let mut answer = Answer::default();
    if root || bytes.trim_ascii_start().starts_with(b"{") {
        let context = decode_programme(bytes)?;
        if let (Some(now), Some(expires)) = (
            context.metadata.get("lexicon_current_time"),
            context.metadata.get("lexicon_expiration_time"),
        ) {
            answer.ttl = lifetime(now, expires);
        }
        for page in context.pages {
            answer.push(page);
        }
    } else {
        // A continuation is a bare ContextPage, not a Context. Both
        // protobufs use tag 4, for tracks and restrictions respectively.
        answer.push(ContextPage::parse_from_bytes(bytes)?);
    }
    Ok(answer)
}

pub async fn read(session: &Session, next: Option<String>) -> Result<Answer> {
    let root = next.is_none();
    let path = next.unwrap_or_else(|| format!("{}&reason=interactive", context_path()));
    let bytes = session.spclient().get_lexicon_page(&path).await?;
    let mut answer = decode(&bytes, root)?;
    answer.recording_ids(session).await;
    Ok(answer)
}

pub fn context(page: ContextPage) -> Context {
    Context {
        uri: Some(URI.into()),
        url: Some(format!("hm:/{}", context_path())),
        metadata: [
            ("lexicon_set_type".into(), "your_dj".into()),
            ("agentic_product_type".into(), "dj".into()),
            ("context_description".into(), "DJ".into()),
            ("autoplay_candidate".into(), "false".into()),
            ("end_of_context_action".into(), "stop".into()),
        ]
        .into(),
        pages: vec![page],
        ..Default::default()
    }
}

#[cfg(test)]
mod tests;
