use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Unavailable,
    Applied,
    Interrupted,
    Uncertain,
    Guarded,
}

pub trait TextTarget {
    fn focused(&self) -> bool;
    fn selection(&self) -> Option<Range<usize>>;
    fn marked(&self) -> Option<Range<usize>>;
    fn read(&self, range: Range<usize>) -> Option<String>;
    fn replace(&self, text: &str, previous: Range<usize>, commit: bool);
}

pub struct Composition<T> {
    client: T,
    start: usize,
    context: Range<usize>,
    prefix: String,
    draft: String,
    active: bool,
}

impl<T: TextTarget> Composition<T> {
    pub fn new(client: T) -> Option<Self> {
        let selection = client.selection()?;
        let start = selection.start;
        if !client.focused()
            || start >= 100_000_000
            || !selection.is_empty()
            || !client.marked()?.is_empty()
        {
            return None;
        }
        let context = start.saturating_sub(12)..start;
        let prefix = if context.is_empty() {
            String::new()
        } else {
            client.read(context.clone())?
        };
        Some(Self {
            client,
            start,
            context,
            prefix,
            draft: String::new(),
            active: true,
        })
    }
    fn range(&self) -> Range<usize> {
        self.start..self.start + self.draft.encode_utf16().count()
    }
    fn matches(&self) -> bool {
        let range = self.range();
        self.active
            && self.client.focused()
            && self.client.selection() == Some(range.end..range.end)
            && (self.context.is_empty()
                || self.client.read(self.context.clone()).as_ref() == Some(&self.prefix))
            && self.client.marked().is_some_and(|m| {
                if self.draft.is_empty() {
                    m.is_empty()
                } else {
                    m == range && self.client.read(m).as_ref() == Some(&self.draft)
                }
            })
    }
    pub fn preview(&mut self, text: &str) -> Edit {
        if text.encode_utf16().count() >= 16384 || !self.matches() {
            self.active = false;
            return Edit::Interrupted;
        }
        if self.draft != text {
            self.client.replace(text, self.range(), false);
            self.draft = text.into();
            if !self.matches() {
                self.active = false;
                return Edit::Uncertain;
            }
        }
        Edit::Applied
    }
    pub fn finish(&mut self, text: Option<&str>) -> Edit {
        let valid = self.matches();
        self.active = false;
        if !valid {
            return Edit::Interrupted;
        }
        if let Some(s) = text.filter(|t| !t.is_empty()) {
            self.client.replace(s, self.range(), true);
            if !self.client.focused()
                || !self.client.marked().is_some_and(|r| r.is_empty())
                || self
                    .client
                    .read(self.start..self.start + s.encode_utf16().count())
                    .as_deref()
                    != Some(s)
            {
                return Edit::Uncertain;
            }
        } else if !self.draft.is_empty() {
            self.client.replace("", self.range(), false);
            if !self.client.marked().is_some_and(|r| r.is_empty())
                || self.client.selection() != Some(self.start..self.start)
            {
                return Edit::Uncertain;
            }
        }
        Edit::Applied
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Insertion {
    count: usize,
    offset: usize,
    start: usize,
    context: Vec<u16>,
}

impl Insertion {
    pub fn capture(
        count: usize,
        caret: usize,
        read: impl FnOnce(Range<usize>) -> Option<Vec<u16>>,
    ) -> Option<Self> {
        if caret > count || count > 100_000_000 {
            return None;
        }
        let start = caret.saturating_sub(16);
        let end = count.min(caret + 16);
        let context = read(start..end)?;
        (context.len() == end - start).then_some(Self {
            count,
            offset: caret,
            start,
            context,
        })
    }

    pub fn confirms(
        &self,
        text: &str,
        count: usize,
        caret: usize,
        web: bool,
        read: impl FnOnce(Range<usize>) -> Option<Vec<u16>>,
    ) -> bool {
        let mut units: Vec<_> = text.encode_utf16().collect();
        let n = units.len();
        if n == 0 {
            return false;
        }
        let pos = self.offset - self.start;
        let suffix = &self.context[pos..];
        if count == self.count + n {
            if caret != self.offset + n {
                return false;
            }
            let mut expected = self.context[..pos].to_vec();
            expected.append(&mut units);
            expected.extend_from_slice(suffix);
            return read(self.start..self.start + expected.len()) == Some(expected);
        }
        if !web || caret != n {
            return false;
        }
        let padding = |tail: &[u16]| tail.iter().all(|c| matches!(c, 0x200b | 10));
        if pos > 0
            && self.context[pos - 1] == 10
            && self.start + self.context.len() == self.count
            && count == n + suffix.len()
            && suffix.first() == Some(&0x200b)
            && padding(suffix)
        {
            units.extend_from_slice(suffix);
            return read(0..count) == Some(units);
        }
        // A caret move over existing text (possibly with different web
        // padding) is not evidence of insertion. Context may be truncated.
        let existing_text = (n..=n + 2).contains(&self.count)
            && self.context.iter().zip(&units).all(|(a, b)| a == b)
            && padding(self.context.get(n..).unwrap_or_default());
        self.offset == 0
            && (n..=n + 2).contains(&count)
            && !existing_text
            && read(0..count)
                .is_some_and(|v| v.len() == count && v.starts_with(&units) && padding(&v[n..]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    #[derive(Clone)]
    struct Buffer(Rc<RefCell<BufferState>>);
    type BufferState = (Vec<u16>, usize, Range<usize>);
    impl TextTarget for Buffer {
        fn focused(&self) -> bool {
            true
        }
        fn selection(&self) -> Option<Range<usize>> {
            let n = self.0.borrow().1;
            Some(n..n)
        }
        fn marked(&self) -> Option<Range<usize>> {
            Some(self.0.borrow().2.clone())
        }
        fn read(&self, r: Range<usize>) -> Option<String> {
            String::from_utf16(self.0.borrow().0.get(r)?).ok()
        }
        fn replace(&self, t: &str, r: Range<usize>, commit: bool) {
            let mut b = self.0.borrow_mut();
            b.1 = r.start + t.encode_utf16().count();
            b.2 = if commit { 0..0 } else { r.start..b.1 };
            b.0.splice(r, t.encode_utf16());
        }
    }
    #[test]
    fn cancel_every_prefix_and_commit_once() {
        let head = "🌙 今天开会\n";
        let tail = "\n保留这里的文字。";
        let old: Vec<_> = format!("{head}{tail}").encode_utf16().collect();
        let middle = head.encode_utf16().count();
        let drafts = [
            "还",
            "还没",
            "还没有确认",
            "还没确认 👩🏽‍💻",
            "还没确认 Lisa 的 API。",
            "Don't replace me.",
            "还没确认 API。",
            "还没确认 API。请等等。",
        ];
        for pos in [0, middle, old.len()] {
            for n in 1..=drafts.len() {
                let b = Buffer(Rc::new(RefCell::new((old.clone(), pos, 0..0))));
                let mut c = Composition::new(b.clone()).unwrap();
                for d in &drafts[..n] {
                    assert_eq!(c.preview(d), Edit::Applied);
                    assert_eq!(b.marked().unwrap().len(), d.encode_utf16().count());
                }
                assert_eq!(c.finish(None), Edit::Applied);
                assert_eq!(c.preview("late"), Edit::Interrupted);
                assert_eq!(c.finish(Some("late")), Edit::Interrupted);
                assert!(b.marked().unwrap().is_empty());
                assert_eq!(b.0.borrow().0, old);
                assert_eq!(b.selection(), Some(pos..pos));
            }
        }
        let b = Buffer(Rc::new(RefCell::new((old, middle, 0..0))));
        let mut c = Composition::new(b.clone()).unwrap();
        for d in drafts {
            assert_eq!(c.preview(d), Edit::Applied)
        }
        assert_eq!(c.finish(Some("请明天确认 API。")), Edit::Applied);
        assert_eq!(
            String::from_utf16(&b.0.borrow().0).unwrap(),
            format!("{head}请明天确认 API。{tail}")
        );
        assert!(b.marked().unwrap().is_empty());
        assert_eq!(c.finish(Some("repeat")), Edit::Interrupted);
    }
    #[test]
    fn exact_readback_and_virtual_prompts() {
        let text = "今天确认 API 👩🏽‍💻";
        let check = |prefix: &str, suffix: &str, result: &str, web: bool, delta: usize| {
            let old: Vec<_> = format!("{prefix}{suffix}").encode_utf16().collect();
            let s = Insertion::capture(old.len(), prefix.encode_utf16().count(), |r| {
                Some(old[r].to_vec())
            })
            .unwrap();
            let new: Vec<_> = result.encode_utf16().collect();
            s.confirms(
                text,
                new.len(),
                text.encode_utf16().count() + delta,
                web,
                |r| new.get(r).map(<[_]>::to_vec),
            )
        };
        let p = "This is a long temporary prompt\n";
        let m = "\u{200b}\n\u{200b}\n\u{200b}";
        let result = format!("{text}{m}");
        assert!(check(p, m, &result, true, 0));
        assert!(!check(p, m, &result, false, 0));
        assert!(!check(p, m, &result, true, 1));
        assert!(!check(p, m, &format!("{text}{result}"), true, 0));
        let prompt = "Ask anything, @ or /";
        assert!(check("", prompt, text, true, 0));
        assert!(check("", prompt, &format!("{text}\n"), true, 0));
        assert!(!check("", prompt, text, false, 0));
        assert!(!check("", prompt, prompt, true, 0));
        assert!(!check("", prompt, &format!("{text}extra"), true, 0));
        assert!(!check("", &format!("{text}\n"), text, true, 0));
        assert!(!check("", text, text, true, 0));
        for padding in ["", "\n", "\u{200b}", "\u{200b}\n"] {
            let unchanged = format!("API{padding}");
            let old: Vec<_> = unchanged.encode_utf16().collect();
            let before = Insertion::capture(old.len(), 0, |r| Some(old[r].to_vec())).unwrap();
            assert!(!before.confirms("API", old.len(), 3, true, |r| Some(old[r].to_vec())));
        }
        let s = Insertion::capture(0, 0, |_| Some(vec![])).unwrap();
        let n = text.encode_utf16().count();
        assert!(s.confirms(text, n, n, false, |_| Some(text.encode_utf16().collect())));
        assert!(!s.confirms(text, n, n, false, |_| None));
        assert!(!s.confirms(text, n, n, false, |_| Some(vec![0; n])));
    }
}
