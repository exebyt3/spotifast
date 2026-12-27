//! Text requests choose real Spotify playlist contexts. They never alter the
//! cursor or history of the personalized programme in the sidebar.

use std::collections::VecDeque;

use super::mood::Mood;
use crate::api::models::Playlist;
use crate::backend::ApiResult;
use crate::i18n::{Locale, gettext};

const MAX_TURNS: usize = 16;

#[derive(Default)]
pub(crate) struct Chat {
    pub open: bool,
    pub focus: bool,
    pub draft: String,
    pub turns: VecDeque<Turn>,
    mood: Option<Mood>,
}

pub(crate) struct Turn {
    pub prompt: String,
    pub reply: Reply,
}

pub(crate) enum Reply {
    Searching,
    Pick(Box<Playlist>),
    Clarify,
    NoMatch,
    Failed,
    Cancelled,
}

impl Chat {
    pub fn cancel(&mut self) {
        if let Some(turn) = self.turns.back_mut()
            && matches!(turn.reply, Reply::Searching)
        {
            turn.reply = Reply::Cancelled;
        }
    }

    pub fn ask(&mut self, prompt: String, locale: Locale) -> Option<String> {
        self.cancel();
        if self.turns.len() == MAX_TURNS {
            self.turns.pop_front();
        }
        // Chips display in every interface language, but their meaning
        // must not depend on which language the listener chose.
        let request = [
            "Focus without vocals",
            "Upbeat indie rock",
            "Night drive",
            "More",
            "Calmer",
            "More energy",
        ]
        .into_iter()
        .find(|&key| gettext(locale, key) == prompt)
        .unwrap_or(&prompt);
        let mood = Mood::parse(request, self.mood.as_ref());
        self.turns.push_back(Turn {
            prompt,
            reply: if mood.is_some() {
                Reply::Searching
            } else {
                Reply::Clarify
            },
        });
        let mood = mood?;
        let query = mood.query();
        self.mood = Some(mood);
        Some(query)
    }

    /// Keep Spotify's relevance order, preferring a fresh result for “more”.
    /// A session search often omits the track count altogether.
    pub fn answer(&mut self, result: ApiResult<Vec<Playlist>>) -> Option<String> {
        let (reply, uri) = match result {
            Ok(items) => {
                let selected = items
                    .into_iter()
                    .filter(|list| {
                        list.uri.starts_with("spotify:playlist:")
                            && list.uri != super::URI
                            && !list.id.is_empty()
                            && !list.name.trim().is_empty()
                            && list
                                .items_count
                                .as_ref()
                                .or(list.tracks.as_ref())
                                .is_none_or(|n| n.total > 0)
                    })
                    .min_by_key(|list| {
                        self.turns.iter().rposition(
                            |turn| matches!(&turn.reply, Reply::Pick(pick) if pick.uri == list.uri),
                        )
                    });
                if let Some(list) = selected {
                    let uri = list.uri.clone();
                    (Reply::Pick(Box::new(list)), Some(uri))
                } else {
                    (Reply::NoMatch, None)
                }
            }
            Err(_) => (Reply::Failed, None),
        };
        let turn = self.turns.back_mut()?;
        if !matches!(turn.reply, Reply::Searching) {
            return None;
        }
        turn.reply = reply;
        uri
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(id: &str) -> Playlist {
        Playlist {
            id: id.to_owned(),
            name: id.to_owned(),
            uri: format!("spotify:playlist:{id}"),
            ..Default::default()
        }
    }

    #[test]
    fn more_rotates_ranked_results_and_skips_empty_and_dj_contexts() {
        let mut chat = Chat::default();
        let mut empty = list("empty");
        empty.items_count = Some(Default::default());
        let mut dj = list("DJ");
        dj.uri = super::super::URI.into();
        for (text, id) in [
            ("для работы без слов", "first"),
            ("ещё", "second"),
            ("more", "first"),
        ] {
            assert_eq!(
                chat.ask(text.into(), Locale::Russian).as_deref(),
                Some("focus instrumental")
            );
            let items = vec![
                Playlist::default(),
                dj.clone(),
                empty.clone(),
                list("first"),
                list("second"),
            ];
            assert_eq!(chat.answer(Ok(items)), Some(list(id).uri));
        }
    }

    #[test]
    fn failures_are_visible_and_history_is_bounded() {
        let mut chat = Chat::default();
        assert!(chat.ask("...".into(), Locale::Russian).is_none());
        assert!(matches!(chat.turns[0].reply, Reply::Clarify));
        chat.ask("jazz".into(), Locale::Russian);
        assert!(
            chat.answer(Err(crate::api::ApiError::NotSignedIn))
                .is_none()
        );
        assert!(matches!(chat.turns[1].reply, Reply::Failed));
        chat.ask("ещё".into(), Locale::Russian);
        assert!(chat.answer(Ok(vec![])).is_none());
        assert!(matches!(chat.turns[2].reply, Reply::NoMatch));
        for _ in 0..MAX_TURNS {
            chat.ask("indie".into(), Locale::Russian);
        }
        assert_eq!(chat.turns.len(), MAX_TURNS);
        assert!(matches!(chat.turns[0].reply, Reply::Cancelled));
    }
}
