//! Composing multiple picker [`Source`]s into one sectioned picker: each child
//! source contributes a titled section, and actions, previews, recency, and
//! keys route back to the row's own source.

use super::super::super::base::key::Key;
use super::row::{MatchOn, Row, RowKey};
use super::source::{Action, ActionId, Feed, Matching, PreviewKind, Resume, Source, SourceKey};

// ========================================================================
// Data Structures
// ========================================================================

/// A [`Source`] combining several named child sources into sections shown in
/// order, forwarding actions, previews, recency, and keys to each row's source.
pub struct MultiSource<O, P = ()> {
    id: &'static str,
    keys: Vec<(usize, RowKey)>,
    match_on: Option<MatchOn>,
    placeholder: String,
    preview: Option<PreviewKind>,
    resume: Resume,
    sections: Vec<SourceSection<O, P>>,
    title: String,
}

/// One titled section of a [`MultiSource`].
struct SourceSection<O, P> {
    heading: String,
    source: Box<dyn Source<O, P>>,
}

// ========================================================================
// MultiSource Implementations
// ========================================================================

impl<O, P> MultiSource<O, P> {
    /// An empty sectioned source named `id`, headed by `title`, reread on
    /// resume.
    pub fn new(id: &'static str, title: impl Into<String>) -> Self {
        Self {
            id,
            keys: Vec::new(),
            match_on: None,
            placeholder: String::new(),
            preview: None,
            resume: Resume::Reread,
            sections: Vec::new(),
            title: title.into(),
        }
    }

    /// Append a section headed by `heading` whose rows come from `source`.
    pub fn section(
        mut self,
        heading: impl Into<String>,
        source: impl Source<O, P> + 'static,
    ) -> Self {
        self.push_section(heading, Box::new(source));
        self
    }

    /// Append a boxed section headed by `heading`.
    pub fn push_section(&mut self, heading: impl Into<String>, source: Box<dyn Source<O, P>>) {
        self.sections.push(SourceSection {
            heading: heading.into(),
            source,
        });
    }

    /// The same source, its empty query line saying `text`.
    pub fn placeholder(self, text: impl Into<String>) -> Self {
        Self {
            placeholder: text.into(),
            ..self
        }
    }

    /// The same source, with a preview of the `kind` given.
    pub fn preview(self, kind: PreviewKind) -> Self {
        Self {
            preview: Some(kind),
            ..self
        }
    }

    /// The same source, resumed as `resume` says.
    pub fn resume(self, resume: Resume) -> Self {
        Self { resume, ..self }
    }

    /// The same source, matching on `on` across all sections.
    pub fn match_on(self, on: MatchOn) -> Self {
        Self {
            match_on: Some(on),
            ..self
        }
    }

    /// Resolve a composite `row` key to `(section_index, child_row_key)`.
    fn resolve(&self, row: RowKey) -> Option<(usize, RowKey)> {
        let at = usize::try_from(row.0).ok()?;
        self.keys.get(at).copied()
    }
}

impl<O, P> Source<O, P> for MultiSource<O, P> {
    fn id(&self) -> &'static str {
        self.id
    }

    fn title(&self) -> String {
        self.title.clone()
    }

    fn name(&self) -> String {
        let name = self.title.split(':').next().unwrap_or(&self.title);
        name.trim().to_string()
    }

    fn matching(&self) -> Matching {
        if let Some(on) = self.match_on {
            return Matching::Words(on);
        }
        let mut combined: Option<MatchOn> = None;
        for section in &self.sections {
            let on = match section.source.matching() {
                Matching::Words(on) | Matching::BySource(on) => Some(on),
                Matching::Answer => None,
            };
            if let Some(on) = on {
                combined = Some(match combined {
                    Some(prev) => prev | on,
                    None => on,
                });
            }
        }
        Matching::Words(combined.unwrap_or(MatchOn::LABEL))
    }

    fn resume(&self) -> Resume {
        self.resume
    }

    fn preview_kind(&self) -> PreviewKind {
        if let Some(kind) = self.preview {
            return kind;
        }
        if self
            .sections
            .iter()
            .any(|section| section.source.preview_kind() == PreviewKind::Panel)
        {
            return PreviewKind::Panel;
        }
        PreviewKind::None
    }

    fn placeholder(&self) -> String {
        self.placeholder.clone()
    }

    fn ranks_recent(&self) -> bool {
        self.sections
            .iter()
            .any(|section| section.source.ranks_recent())
    }

    fn shows_icons(&self) -> bool {
        self.sections
            .iter()
            .any(|section| section.source.shows_icons())
    }

    fn recency_name(&self, row: RowKey) -> Option<String> {
        let (section, key) = self.resolve(row)?;
        self.sections.get(section)?.source.recency_name(key)
    }

    fn feed(&mut self, query: &str) -> Feed {
        self.keys.clear();
        let mut all = Vec::new();
        let mut first_error = None;
        for (section_idx, section) in self.sections.iter_mut().enumerate() {
            let rows = match section.source.feed(query) {
                Feed::Fixed(rows) => rows,
                Feed::Stream(rx) => {
                    let mut collected = Vec::new();
                    for batch in rx {
                        collected.extend(batch.rows);
                        if batch.error.is_some() && first_error.is_none() {
                            first_error = batch.error;
                        }
                        if batch.done {
                            break;
                        }
                    }
                    collected
                }
                Feed::Failed(why) => {
                    if first_error.is_none() {
                        first_error = Some(why);
                    }
                    Vec::new()
                }
            };
            for row in rows {
                let composite = RowKey(self.keys.len() as u64);
                self.keys.push((section_idx, row.key));
                all.push(Row {
                    key: composite,
                    section: Some(section.heading.clone()),
                    ..row
                });
            }
        }
        if all.is_empty()
            && let Some(error) = first_error
        {
            return Feed::Failed(error);
        }
        Feed::Fixed(all)
    }

    fn actions(&self, row: RowKey) -> Vec<Action> {
        let Some((section, key)) = self.resolve(row) else {
            return Vec::new();
        };
        self.sections
            .get(section)
            .map_or_else(Vec::new, |section| section.source.actions(key))
    }

    fn run(&mut self, action: ActionId, row: RowKey, query: &str) -> Option<O> {
        let (section, key) = self.resolve(row)?;
        self.sections
            .get_mut(section)?
            .source
            .run(action, key, query)
    }

    fn preview(&self, row: RowKey) -> Option<P> {
        let (section, key) = self.resolve(row)?;
        self.sections.get(section)?.source.preview(key)
    }

    fn key(&mut self, key: &Key, row: Option<RowKey>, query: &str) -> Option<SourceKey<O>> {
        let (section, child_key) = self.resolve(row?)?;
        self.sections
            .get_mut(section)?
            .source
            .key(key, Some(child_key), query)
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::super::list::FixedSource;
    use super::*;

    #[test]
    fn test_multi_source_tags_rows_by_section_and_routes_actions_to_their_source() {
        let first = FixedSource::new(
            "panes",
            "Panes",
            vec![Row::new(RowKey(0), "main.rs")],
            "Focus",
            |key| Some(format!("pane:{}", key.0)),
        );
        let second = FixedSource::new(
            "files",
            "Files",
            vec![Row::new(RowKey(0), "Cargo.toml")],
            "Open",
            |key| Some(format!("file:{}", key.0)),
        );
        let mut multi: MultiSource<String> = MultiSource::new("recent", "Recent")
            .section("Panes", first)
            .section("Files", second);
        let Feed::Fixed(rows) = multi.feed("") else {
            panic!("fixed feed expected");
        };
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].section.as_deref(), Some("Panes"));
        assert_eq!(rows[1].section.as_deref(), Some("Files"));
        assert_ne!(rows[0].key, rows[1].key, "composite keys must not collide");

        let pane_act = multi.actions(rows[0].key)[0].id;
        let file_act = multi.actions(rows[1].key)[0].id;
        assert_eq!(
            multi.run(pane_act, rows[0].key, ""),
            Some("pane:0".to_string())
        );
        assert_eq!(
            multi.run(file_act, rows[1].key, ""),
            Some("file:0".to_string())
        );
    }
}
