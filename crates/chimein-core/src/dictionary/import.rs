use super::*;

pub const MAX_FILE_BYTES: usize = 1024 * 1024;
const MAX_ROWS: usize = 2000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowStatus {
    New,
    Duplicate,
    Conflict,
    Invalid,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportPreview {
    pub rows: Vec<(usize, String, RowStatus)>,
    pub merged: PersonalDictionary,
}

impl ImportPreview {
    pub fn count(&self, status: RowStatus) -> usize {
        self.rows.iter().filter(|row| row.2 == status).count()
    }
}

impl PersonalDictionary {
    pub fn preview(&self, bytes: &[u8]) -> Result<ImportPreview> {
        ensure!(bytes.len() <= MAX_FILE_BYTES, "File too large");
        let text = std::str::from_utf8(bytes)?;
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut merged = self.clone();
        let mut owners = HashMap::new();
        let mut ids: HashSet<_> = self.entries.iter().map(|e| e.id.clone()).collect();
        for (idx, entry) in self.entries.iter().enumerate() {
            for form in entry.forms() {
                owners.insert(form.to_lowercase(), idx);
            }
        }
        let mut rows = Vec::new();
        let mut serial = 0;
        for (index, line) in text.lines().enumerate() {
            ensure!(index < MAX_ROWS, "Too many lines");
            if line.trim().is_empty()
                || (rows.is_empty() && line.eq_ignore_ascii_case("preferred\taliases"))
            {
                continue;
            }
            let (term, aliases) = line.split_once('\t').unwrap_or((line, ""));
            let parts = aliases
                .split([',', '，'])
                .take(MAX_ALIASES + 1)
                .map(String::from)
                .collect::<Vec<_>>();
            let invalid = aliases.contains('\t')
                || parts.len() > MAX_ALIASES
                || (!aliases.trim().is_empty() && parts.iter().any(|a| a.trim().is_empty()));
            let entry = DictionaryEntry::checked("pending".into(), term.into(), parts);
            let status = match entry {
                Ok(mut e) if !invalid => {
                    if let Some(&n) = owners.get(&e.preferred.to_lowercase()) {
                        let old = &merged.entries[n];
                        if old.preferred == e.preferred
                            && e.aliases
                                .iter()
                                .all(|a| old.forms().any(|f| f.to_lowercase() == a.to_lowercase()))
                        {
                            RowStatus::Duplicate
                        } else {
                            RowStatus::Conflict
                        }
                    } else if e
                        .aliases
                        .iter()
                        .any(|a| owners.contains_key(&a.to_lowercase()))
                    {
                        RowStatus::Conflict
                    } else {
                        ensure!(merged.entries.len() < MAX_ENTRIES, "Dictionary full");
                        loop {
                            serial += 1;
                            e.id = format!("import-{serial}");
                            if ids.insert(e.id.clone()) {
                                break;
                            }
                        }
                        for form in e.forms() {
                            owners.insert(form.to_lowercase(), merged.entries.len());
                        }
                        merged.entries.push(e);
                        RowStatus::New
                    }
                }
                _ => RowStatus::Invalid,
            };
            let display = if status == RowStatus::Invalid && line.chars().count() > 256 {
                format!("{}…", line.chars().take(256).collect::<String>())
            } else {
                line.to_owned()
            };
            rows.push((
                index + 1,
                display
                    .replace('\t', " · ")
                    .chars()
                    .filter(|c| !c.is_control())
                    .collect(),
                status,
            ));
        }
        ensure!(!rows.is_empty(), "No terms");
        Ok(ImportPreview { rows, merged })
    }
}
