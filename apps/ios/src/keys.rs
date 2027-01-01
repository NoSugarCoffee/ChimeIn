use crate::candidate::Candidate;

#[derive(Default)]
pub struct Keys {
    pub upper: bool,
    pub numbers: bool,
    shown: Option<(String, Candidate)>,
    armed: bool,
}

#[derive(Debug, PartialEq)]
pub enum Key<'a> {
    Layout,
    Insert(&'a str),
    Delete,
    Ignore,
}

impl Keys {
    pub fn type_key<'a>(&mut self, key: &'a str, allow_return: bool) -> Key<'a> {
        self.cancel();
        match key {
            "⇧" => {
                self.upper = !self.upper;
                Key::Layout
            }
            "123" | "ABC" => {
                self.numbers = !self.numbers;
                self.upper = false;
                Key::Layout
            }
            "⌫" => Key::Delete,
            "Space" | "空格" => Key::Insert(" "),
            "↵" if allow_return => Key::Insert("\n"),
            "↵" => Key::Ignore,
            _ => Key::Insert(key),
        }
    }

    pub fn show(&mut self, offer: Option<(String, Candidate)>) {
        if self.shown != offer {
            self.cancel();
            self.shown = offer;
        }
    }

    pub fn arm(&mut self, field: Option<String>) {
        self.armed = self
            .shown
            .as_ref()
            .is_some_and(|(doc, item)| field.as_ref() == Some(doc) && item.remaining() > 0);
    }

    pub fn cancel(&mut self) {
        self.armed = false;
    }

    pub fn take(&mut self, field: &str) -> Option<Candidate> {
        if !std::mem::take(&mut self.armed) {
            return None;
        }
        let (doc, candidate) = self.shown.take()?;
        (doc == field && candidate.remaining() > 0).then_some(candidate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn insertion_requires_one_uninterrupted_press_in_the_same_document() {
        let mut keys = Keys::default();
        let item = Candidate::new("请 Lisa 确认 API。");
        let show = Some(("a".to_owned(), item.clone()));
        keys.show(show.clone());
        keys.arm(Some("a".into()));
        assert!(keys.take("b").is_none());
        keys.show(show.clone());
        keys.arm(Some("a".into()));
        keys.show(Some(("a".into(), Candidate::new("new"))));
        assert!(keys.take("a").is_none());
        keys.show(show.clone());
        keys.arm(Some("a".into()));
        keys.cancel();
        assert!(keys.take("a").is_none());
        keys.arm(None);
        assert!(keys.take("a").is_none());
        keys.arm(Some("a".into()));
        keys.type_key("⌫", false);
        assert!(keys.take("a").is_none());
        keys.arm(Some("a".into()));
        keys.show(Some(("b".into(), item.clone())));
        assert!(keys.take("b").is_none());
        keys.show(show.clone());
        keys.arm(Some("a".into()));
        keys.show(show);
        assert_eq!(keys.take("a").unwrap().id, item.id);
        assert!(keys.take("a").is_none());
    }

    #[test]
    fn return_requires_a_plain_return_key() {
        let mut keys = Keys::default();
        assert_eq!(keys.type_key("↵", false), Key::Ignore);
        assert_eq!(keys.type_key("↵", true), Key::Insert("\n"));
        assert_eq!(keys.type_key("⇧", false), Key::Layout);
        assert!(keys.upper);
        keys.type_key("123", false);
        assert!(keys.numbers && !keys.upper);
    }
}
