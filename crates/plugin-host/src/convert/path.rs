//! Element_Path: where an Element sits in its Definition (Addition C-35).

/// One level of a path: its type and, unless it is the last, the 1-based
/// sequence position of the next Element.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PathSegment {
    pub(crate) type_name: Option<String>,
    pub(crate) next_index: Option<usize>,
}

/// The position of an Element in its Definition.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ElementPath {
    segments: Vec<PathSegment>,
}

impl ElementPath {
    /// The path of the root Element.
    pub(crate) fn root(type_name: Option<&str>) -> Self {
        Self {
            segments: vec![PathSegment {
                type_name: type_name.map(str::to_owned),
                next_index: None,
            }],
        }
    }

    /// The path of a child at `index` in the current Element's sequence part.
    pub(crate) fn child(&self, index: usize, type_name: Option<&str>) -> Self {
        let mut segments = self.segments.clone();
        if let Some(last) = segments.last_mut() {
            last.next_index = Some(index);
        }
        segments.push(PathSegment {
            type_name: type_name.map(str::to_owned),
            next_index: None,
        });
        Self { segments }
    }

    /// Replaces the last segment's type, for a child whose type was read late.
    pub(crate) fn with_last_type(mut self, type_name: Option<&str>) -> Self {
        if let Some(last) = self.segments.last_mut() {
            last.type_name = type_name.map(str::to_owned);
        }
        self
    }

    /// The path as `column/2:row/1:text`.
    pub(crate) fn render(&self) -> String {
        let mut text = String::new();
        for (index, segment) in self.segments.iter().enumerate() {
            text.push_str(segment.type_name.as_deref().unwrap_or("?"));
            if index + 1 < self.segments.len()
                && let Some(position) = segment.next_index
            {
                text.push('/');
                text.push_str(&position.to_string());
                text.push(':');
            }
        }
        text
    }

    /// The segments, for tests.
    pub(crate) fn len(&self) -> usize {
        self.segments.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_render_with_positions_and_question_marks() {
        let root = ElementPath::root(Some("column"));
        let row = root.child(2, Some("row"));
        let text = row.child(1, Some("text"));
        assert_eq!(text.render(), "column/2:row/1:text");

        let unknown = root.child(1, None);
        assert_eq!(unknown.render(), "column/1:?");
        assert_eq!(ElementPath::root(None).render(), "?");
    }
}
