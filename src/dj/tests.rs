use super::*;
use serde_json::json;

fn uri(id: u32) -> String {
    format!("spotify:track:{id:022}")
}

fn song(id: u32, segment: u32) -> ContextTrack {
    ContextTrack {
        uri: Some(uri(id)),
        metadata: [("segment".into(), segment.to_string())].into(),
        ..Default::default()
    }
}

#[test]
fn interactive_session_preserves_opaque_cursors_and_uses_the_server_clock() {
    let next = format!("{ROOT}/000?previousSegmentId=XX&requestId=a%2Bb");
    let root = json!({"metadata": {
        "lexicon_current_time":"2026-12-19T14:35:37Z",
        "lexicon_expiration_time":"2026-12-19T18:30:00Z"
    },"pages":[{"next_page_url":format!("hm:/{next}")} ]});
    let mut show = Programme::default();
    let answer = decode(root.to_string().as_bytes(), true).unwrap();
    assert_eq!(answer.ttl, Some(Duration::from_secs(14063)));
    assert!(show.accept(answer).unwrap().tracks.is_empty());
    assert_eq!(show.cursor.path(), Some(next));
    show.cursor.expires = Some(Instant::now());
    assert_eq!(show.cursor.path(), None);
    assert!(continuation("hm://another-service/session").is_none());
    assert!(continuation("https://example.com/").is_none());
}

#[test]
fn a_bare_protobuf_continuation_keeps_segment_attribution() {
    let page = ContextPage {
        tracks: vec![song(1, 1), song(2, 1), song(3, 2)],
        next_page_url: Some(format!("hm:/{ROOT}/next")),
        ..Default::default()
    };
    for (bytes, root) in [
        (page.write_to_bytes().unwrap(), false),
        (context(page).write_to_bytes().unwrap(), true),
    ] {
        let answer = decode(&bytes, root).unwrap();
        assert_eq!(answer.segments.len(), 2);
        assert_eq!(answer.next, Some(format!("{ROOT}/next")));
        let page = Programme::default().accept(answer).unwrap();
        assert_eq!(page.tracks[0].metadata["dj.jump_target"], "true");
        assert!(!page.tracks[1].metadata.contains_key("dj.jump_target"));
        assert_eq!(page.tracks[2].metadata["segment"], "2");
    }
}

#[test]
fn consecutive_sets_from_the_same_artist_stay_in_spotify_order() {
    let mut show = Programme::default();
    for (segment, ids) in [(1, [5, 3, 1]), (2, [6, 2, 4])] {
        let tracks = ids.map(|id| {
            let mut track = song(id, segment);
            track
                .metadata
                .insert("source.seed_artist_uri".into(), "same".into());
            track
        });
        let page = show
            .accept(Answer {
                segments: vec![tracks.to_vec()],
                ..Default::default()
            })
            .unwrap();
        let order: Vec<_> = page.tracks.iter().map(|t| t.uri().to_string()).collect();
        assert_eq!(order, ids.map(uri));
    }
}

#[test]
fn buffering_and_jumps_are_not_plays_and_reissues_share_a_recording() {
    let page = json!({"nextPageUrl":format!("hm:/{ROOT}/next"),"tracks":[
        {"uri":uri(1),"metadata":{"decision_id":"server","narration.intro.ssml":"not for Connect"}},
        {"uri":uri(2)},{"uri":uri(3)},{"uri":uri(1)},{"uri":"spotify:ad:invalid"}
    ]});
    let read = || {
        let mut answer = decode(page.to_string().as_bytes(), false).unwrap();
        answer.isrcs.insert(uri(1), "SAME".into());
        answer.isrcs.insert(uri(2), "SAME".into());
        answer
    };
    let mut show = Programme::default();
    let first = show.accept(read()).unwrap();
    assert_eq!(first.tracks.len(), 2);
    assert_eq!(first.tracks[0].metadata["decision_id"], "server");
    assert!(
        !first.tracks[0]
            .metadata
            .contains_key("narration.intro.ssml")
    );
    assert!(show.history.is_empty());
    assert!(!show.started(uri(4)));
    assert!(show.started(uri(1)));
    assert!(!show.started(uri(1)));
    let mut again = Programme {
        history: show.history,
        ..Default::default()
    };
    let next = again.accept(read()).unwrap();
    assert_eq!(next.tracks.len(), 1);
    assert_eq!(next.tracks[0].uri(), uri(3));
    assert_eq!(next.tracks[0].metadata["dj.jump_target"], "true");
}

#[test]
fn repeated_cursor_never_falls_back_to_replaying_the_entire_session() {
    let mut show = Programme::default();
    let repeat = || Answer {
        segments: vec![vec![song(1, 1)]],
        next: Some("same".into()),
        ..Default::default()
    };
    assert_eq!(show.accept(repeat()).unwrap().tracks.len(), 1);
    assert!(show.accept(repeat()).unwrap().tracks.is_empty());
    assert_eq!(show.cursor.path(), None);
    assert!(show.accept(repeat()).unwrap().tracks.is_empty());
    assert!(show.accept(repeat()).is_err());
}

#[test]
fn a_long_show_never_restarts_at_an_earlier_page() {
    let mut show = Programme::default();
    for segment in 0..300 {
        let first = 5 * segment;
        let answer = Answer {
            segments: vec![(first..first + 5).map(|id| song(id, segment)).collect()],
            next: Some(segment.to_string()),
            ..Default::default()
        };
        let page = show.accept(answer).unwrap();
        assert_eq!(page.tracks.len(), 5);
        for track in page.tracks {
            assert!(show.started(track.uri().to_string()));
        }
    }
    assert_eq!(show.history.len(), RECENT);
    assert_eq!(show.cursor.path().as_deref(), Some("299"));
}

// A redacted capture is supplied only at run time, never embedded in the
// repository. Each row is [track, segment, subtitle, seed artist]. The
// catalogue is keyed by track: [primary artist, ms, ISRC, liked, recent].
type Row = [u32; 4];
#[derive(Deserialize)]
struct Capture {
    runs: Vec<Vec<Vec<Row>>>,
    tracks: HashMap<u32, [u32; 5]>,
    played: Vec<u32>,
    radios: Vec<Vec<Row>>,
}

// 4c6ba11: the page that crosses 20 is included in full, and all issued
// tracks (not the radio fallback) go into the next launch's denylist.
fn legacy(pages: &[Vec<Row>], played: &mut Vec<u32>) -> Vec<Row> {
    let mut seen: HashSet<_> = played.iter().copied().collect();
    let mut fresh = Vec::new();
    let mut all = Vec::new();
    for page in pages.iter().take(12) {
        for &row in page {
            if seen.insert(row[0]) {
                fresh.push(row);
            }
            all.push(row);
        }
        if fresh.len() >= 20 {
            break;
        }
    }
    let rows = if fresh.is_empty() { all } else { fresh };
    played.extend(rows.iter().map(|row| row[0]));
    played.drain(..played.len().saturating_sub(1000));
    rows
}

impl Capture {
    fn metrics(&self, rows: &[Row]) -> serde_json::Value {
        let distinct = |values: Vec<u32>| {
            values
                .into_iter()
                .filter(|v| *v != 0)
                .collect::<HashSet<_>>()
                .len()
        };
        let column = |i: usize| {
            rows.iter()
                .map(|row| self.tracks[&row[0]][i])
                .collect::<Vec<_>>()
        };
        let artists = column(0);
        assert!(!artists.contains(&0));
        let recordings: HashSet<_> = rows
            .iter()
            .map(|row| {
                let code = self.tracks[&row[0]][2];
                if code == 0 { (0, row[0]) } else { (1, code) }
            })
            .collect();
        let mut frequencies = HashMap::new();
        for artist in &artists {
            *frequencies.entry(artist).or_insert(0_u32) += 1;
        }
        let max_artist = frequencies.values().max().copied().unwrap_or_default();
        json!({"n":rows.len(),"unique":distinct(rows.iter().map(|r|r[0]).collect()),"recordings":recordings.len(),
            "artists":distinct(artists),"max_artist":max_artist,"liked":column(3).iter().sum::<u32>(),
            "mins":column(1).iter().sum::<u32>()/60000,"dj":rows.iter().filter(|r|r[1]!=0).count(),
            "seed_artists":distinct(rows.iter().map(|r|r[3]).collect())})
    }

    fn interactive(&self, pages: &[Vec<Row>], history: &mut History, count: usize) -> Vec<Row> {
        let mut show = Programme {
            history: std::mem::take(history),
            ..Default::default()
        };
        let mut out = Vec::new();
        for (index, rows) in pages.iter().enumerate() {
            let mut page = json!({
                "next_page_url":format!("hm:/{ROOT}/session?previousSegmentId={index}&requestId=r"),
                "tracks":rows.iter().enumerate().map(|(n,&[id,segment,_,seed])| {
                    let mut metadata=json!({"segment":segment.to_string()});
                    if n==0 {metadata["dj.jump_target"]=json!("true");}
                    if seed!=0 {metadata["source.seed_artist_uri"]=json!(seed.to_string());}
                    json!({"uri":uri(id),"uid":id.to_string(),"metadata":metadata})
                }).collect::<Vec<_>>()
            });
            if index == 0 {
                page = json!({"pages":[page]});
            } else {
                assert!(show.cursor.path().is_some());
            }
            let mut answer = decode(page.to_string().as_bytes(), index == 0).unwrap();
            for &[id, ..] in rows {
                let code = self.tracks[&id][2];
                if code != 0 {
                    answer.isrcs.insert(uri(id), code.to_string());
                }
            }
            for track in show.accept(answer).unwrap().tracks {
                let row = rows.iter().find(|r| uri(r[0]) == track.uri()).unwrap();
                assert!(show.started(track.uri().to_owned()));
                out.push(*row);
                if out.len() == count {
                    break;
                }
            }
            if out.len() == count {
                break;
            }
        }
        let saved = serde_json::to_vec(&show.history).unwrap();
        *history = serde_json::from_slice(&saved).unwrap();
        out
    }
}

#[test]
#[ignore = "requires anonymized DJ_SAMPLE in CI"]
fn replay() {
    let sample: Capture = serde_json::from_str(&std::env::var("DJ_SAMPLE").unwrap()).unwrap();
    let mut played = sample.played.clone();
    let mut history = History::new();
    let mut before = Vec::new();
    let mut after = Vec::new();
    for (i, radio) in sample.radios.iter().enumerate() {
        let mut old = legacy(&sample.runs[i], &mut played);
        let initial = old.len();
        old.extend_from_slice(radio);
        let new = sample.interactive(&sample.runs[i + sample.radios.len()], &mut history, 60);
        let size = 60.min(old.len()).min(new.len());
        println!(
            "DJ_RUN {}",
            json!({"start":i+1,"initial":initial,"old":sample.metrics(&old[..size]),"new":sample.metrics(&new[..size])})
        );
        before.extend_from_slice(&old[..size]);
        after.extend_from_slice(&new[..size]);
        if i == 0 {
            let long =
                sample.interactive(&sample.runs[sample.radios.len()], &mut History::new(), 100);
            let len = long.len().min(old.len());
            println!(
                "DJ_LONG {}",
                json!({"old":sample.metrics(&old[..len]),"new":sample.metrics(&long[..len])})
            );
        }
    }
    println!(
        "DJ_TOTAL {}",
        json!({"old":sample.metrics(&before),"new":sample.metrics(&after)})
    );
    assert_eq!(after.len(), 180);
    assert_eq!(sample.metrics(&after)["recordings"], after.len());
}
