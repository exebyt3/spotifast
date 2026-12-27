//! Only Spotify supplies the text and tracks. A failed operation is not a DJ message.
use std::collections::VecDeque;

#[derive(Default)]
pub(crate) struct Chat {
    pub open: bool,
    pub focus: bool,
    pub suggestions: Vec<String>,
    pub draft: String,
    pub turns: VecDeque<Turn>,
}

pub(crate) struct Turn {
    pub prompt: String,
    pub reply: Reply,
}

pub(crate) enum Reply {
    Waiting,
    Answer { text: String, tracks: Vec<String> },
    Failed(String),
    Cancelled,
}

impl Chat {
    pub fn waiting(&self) -> bool {
        matches!(self.turns.back().map(|t| &t.reply), Some(Reply::Waiting))
    }

    pub fn start(&mut self, prompt: &str) -> bool {
        if self.waiting() || prompt.trim().is_empty() || prompt.chars().count() > 200 {
            return false;
        }
        if self.turns.len() == 16 {
            self.turns.pop_front();
        }
        self.turns.push_back(Turn {
            prompt: prompt.into(),
            reply: Reply::Waiting,
        });
        true
    }

    pub fn finish(&mut self, reply: Reply) -> bool {
        if let Some(turn) = self.turns.back_mut()
            && matches!(turn.reply, Reply::Waiting)
        {
            turn.reply = reply;
            return true;
        }
        false
    }
}
