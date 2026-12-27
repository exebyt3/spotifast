//! Turn a request into a short playlist search, not a list of track filters.

const MAX_TERMS: usize = 4;
const MAX_TERM_CHARS: usize = 32;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Mood {
    vibe: Option<&'static str>,
    terms: Vec<String>,
    vocals: Option<&'static str>,
}

impl Mood {
    pub(crate) fn parse(text: &str, previous: Option<&Self>) -> Option<Self> {
        let mut mood = Self::default();
        let mut refine = false;
        let mut negative = false;
        let mut exclude = Vec::new();
        let mut opposite = None;
        let mut artist = false;
        let text = text
            .to_lowercase()
            .replace('ё', "е")
            .replace("in the style of", "like");

        for token in text.split(|c: char| c.is_whitespace() || ",;:!?".contains(c)) {
            let word = token.trim_matches(|c: char| !c.is_alphanumeric());
            if word.is_empty() || word.chars().count() > MAX_TERM_CHARS {
                continue;
            }
            // After “like”, even “No Doubt” and “Duran Duran” are literal.
            if matches!(word, "как" | "стиле" | "like") && !negative {
                artist = true;
                continue;
            }
            if matches!(
                word,
                "без" | "но" | "without" | "but" | "please" | "пожалуйста"
            ) {
                artist = false;
            }
            if artist {
                if mood.terms.len() < MAX_TERMS {
                    mood.terms.push(word.to_owned());
                }
                continue;
            }
            match word {
                "еще" | "снова" | "больше" | "побольше" | "повтори" | "more" | "again"
                | "another" | "same" | "repeat" => {
                    refine = true;
                    continue;
                }
                "без" | "не" | "нет" | "никакого" | "никаких" | "меньше" | "поменьше" | "no"
                | "not" | "without" | "less" | "don't" | "dont" => {
                    negative = true;
                    continue;
                }
                _ if FILLER.split_whitespace().any(|skip| skip == word) => continue,
                _ => {}
            }
            let negated = std::mem::take(&mut negative);
            let term = keyword(word);
            if matches!(term, "instrumental" | "vocal") {
                if (term == "vocal") == negated {
                    mood.vocals = Some("instrumental");
                } else {
                    mood.vocals.get_or_insert("vocal");
                }
                refine = true;
            } else if let Some((vibe, inverse)) = vibe(term) {
                refine |= negated || ["ее", "ей", "er", "тише"].iter().any(|s| word.ends_with(s));
                if negated {
                    opposite = Some(inverse);
                } else {
                    mood.vibe = Some(vibe);
                }
            } else if negated {
                exclude.push(term.to_owned());
                refine = true;
            } else if mood.terms.len() < MAX_TERMS
                && (term == word || !mood.terms.iter().any(|s| s == term))
            {
                mood.terms.push(term.to_owned());
            }
        }

        // A named style, activity or artist starts a new search. Only short
        // adjustments and requests for another playlist borrow the last one.
        let add_bass = refine && mood.terms == ["bass"];
        if mood.terms.is_empty() || add_bass {
            mood.vibe = mood.vibe.or(opposite);
            if refine && let Some(previous) = previous {
                mood.terms.clone_from(&previous.terms);
                if add_bass && !mood.terms.iter().any(|term| term == "bass") {
                    mood.terms.truncate(MAX_TERMS - 1);
                    mood.terms.push("bass".into());
                }
                mood.vibe = mood.vibe.or(previous.vibe);
                mood.vocals = mood.vocals.or(previous.vocals);
            }
        }
        mood.terms.retain(|term| !exclude.contains(term));
        (mood != Self::default()).then_some(mood)
    }

    pub(crate) fn query(&self) -> String {
        self.vibe
            .into_iter()
            .chain(self.terms.iter().map(String::as_str))
            .chain(self.vocals)
            .collect::<Vec<_>>()
            .join(" ")
    }
}

const FILLER: &str = "а и или но бы в во с со из на мне я давай дай сделай включи поставь запусти
    подбери найди хочу хочется можно пожалуйста послушать слушать под для чтобы только очень слишком
    немного чуть чуть-чуть теперь сейчас что-то что-нибудь что нибудь чего-нибудь чего-то такое такой так
    же подобное похожее похожую похожий как стиле духе типа музыку музыки музыка трек треки песни песен песню
    плейлист подборку настроение настроения по вайбу вайб фон фоном похожие надо нужно такого таком похожего у меня сегодня
    i i'd want please can could you play find put on some something like for me a bit little similar
    of to listen music playlist songs tracks mood vibes with and but too very just now this that kind stuff feel sounding";

// Russian stems cover inflections. Leave unfamiliar words (including names)
// intact so niche genres need no local dictionary.
const KEYWORDS: &[(&str, &str)] = &[
    (
        "chill",
        "спокой поспокой потиш тиш тих расслаб релакс чил помягч мягк медлен помедлен",
    ),
    (
        "upbeat",
        "бодр пободр энерг поэнерг драйв весел повесел быстр побыстр кача заряж",
    ),
    ("sad", "груст погруст печаль попечаль меланхол тоск депресс"),
    ("dark", "мрач помрач темн потемн"),
    ("romantic", "романти"),
    ("instrumental", "инструментал"),
    ("vocal", "вокал слов текст пения голос"),
    (
        "focus",
        "работ учеб сосредоточ концентраци фокус программирован кодинг",
    ),
    ("sleep", "заснуть уснуть засып"),
    ("workout", "трениров спортзал"),
    ("running", "бег пробеж"),
    ("dance", "танц потанц"),
    ("party", "вечерин тусов"),
    ("night", "ноч"),
    ("drive", "поездк дорог машин езды"),
    ("jazz", "джаз"),
    ("bass", "баса басом басов"),
    ("rock", "рок"),
    ("rap", "рэп репа"),
    ("russian", "русск отечествен"),
    ("heavy", "тяжел потяжел жестк пожест"),
    ("metal", "метал"),
    ("electronic", "электрон"),
    ("classical", "классик классич"),
    ("lofi", "лофи лоуфай лоу-фай"),
];

fn keyword(word: &str) -> &str {
    match word {
        "lyrics" | "words" | "singing" | "vocals" => "vocal",
        "instrumentals" => "instrumental",
        "зал" | "зала" | "зале" => "workout",
        "сна" | "сон" | "сном" | "спать" => "sleep",
        "90-х" | "90х" | "девяностых" => "90s",
        "инди-рок" => "indie rock",
        "инди" => "indie",
        "бас" => "bass",
        _ => KEYWORDS
            .iter()
            .find(|(_, roots)| roots.split_whitespace().any(|root| word.starts_with(root)))
            .map_or(word, |(term, _)| term),
    }
}

fn vibe(word: &str) -> Option<(&'static str, &'static str)> {
    Some(match word {
        "chill" | "calm" | "calmer" | "slower" | "softer" | "relaxing" | "mellow" => {
            ("chill", "upbeat")
        }
        "upbeat" | "energy" | "energetic" | "faster" | "hype" => ("upbeat", "chill"),
        "sad" | "sadder" | "melancholy" => ("sad", "happy"),
        "happy" | "happier" => ("happy", "sad"),
        "dark" | "darker" => ("dark", "happy"),
        "heavy" | "heavier" => ("heavy", "soft"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_short_playlist_searches() {
        for (text, query) in [
            (
                "Хочу что-нибудь спокойное для работы без слов!",
                "chill focus instrumental",
            ),
            ("night drive", "night drive"),
            ("upbeat indie rock", "upbeat indie rock"),
            ("something like Daft Punk", "daft punk"),
            ("включи пожалуйста грустный UK garage", "sad uk garage"),
            ("В стиле Машина времени", "машина времени"),
            ("in the style of No Doubt", "no doubt"),
            ("Duran Duran", "duran duran"),
            ("для ночной поездки", "night drive"),
            ("не грустное, а бодрый джаз", "upbeat jazz"),
            ("рок без рэпа", "rock"),
            ("включи русский рэп", "russian rap"),
            ("рок 90-х", "rock 90s"),
            ("no vocals", "instrumental"),
            ("без слов и вокала", "instrumental"),
            ("not too sad", "happy"),
        ] {
            assert_eq!(Mood::parse(text, None).unwrap().query(), query, "{text}");
        }
    }

    #[test]
    fn adjusts_the_last_request_but_not_a_new_artist_or_style() {
        let mut previous = None;
        for (text, query) in [
            ("night drive", "night drive"),
            ("побольше энергии", "upbeat night drive"),
            ("погрустнее", "sad night drive"),
            ("без вокала", "sad night drive instrumental"),
            ("ещё", "sad night drive instrumental"),
            ("а теперь джаз", "jazz"),
            ("more energy", "upbeat jazz"),
            ("slower", "chill jazz"),
            ("more like Daft Punk", "daft punk"),
            ("without lyrics", "daft punk instrumental"),
            ("The Weeknd", "the weeknd"),
            ("бодрое в дорогу", "upbeat drive"),
            ("больше баса", "upbeat drive bass"),
            ("без баса", "upbeat drive"),
            ("рок", "rock"),
            ("потяжелее", "heavy rock"),
        ] {
            previous = Mood::parse(text, previous.as_ref());
            assert_eq!(previous.as_ref().unwrap().query(), query, "{text}");
        }
    }

    #[test]
    fn ignores_empty_requests_and_bounds_free_text() {
        for text in [" ", "...", "🎧", "ещё", "пожалуйста", "без рока"] {
            assert!(Mood::parse(text, None).is_none());
        }
        let mood = Mood::parse("one two three four five six", None).unwrap();
        assert_eq!(mood.query(), "one two three four");
    }
}
