//! Property tests for the shipped notes plugin (Requirements 20, 21, 22).

mod notes_support;

use proptest::prelude::*;

/// The title, tags, and excerpt of one scraped entry.
fn fields_of(
    page: &notes_support::Page,
    name: &str,
) -> (Option<String>, Vec<String>, Option<String>) {
    let fields = page.fields_of(name);
    let title = fields.get("title").and_then(notes_support::string_of);
    let tags = fields
        .get("tags")
        .map(notes_support::list_of)
        .unwrap_or_default();
    let excerpt = fields.get("excerpt").and_then(notes_support::string_of);
    (title, tags, excerpt)
}

/// The fields as text, for an exact comparison between two spellings.
fn text_fields(page: &notes_support::Page, name: &str) -> (Option<String>, Vec<String>) {
    let (title, tags, _) = fields_of(page, name);
    (title, tags)
}

/// A front-mattered document whose tags are a block list.
fn block_tag_document(tags: &[String], title: Option<&str>) -> Vec<u8> {
    let mut lines = vec!["---".to_owned()];
    if let Some(title) = title {
        lines.push(format!("title: {title}"));
    }
    lines.push("tags:".to_owned());
    for tag in tags {
        lines.push(format!("  - {tag}"));
    }
    lines.push("---".to_owned());
    lines.push("body".to_owned());
    lines.join("\n").into_bytes()
}

/// The tags a front matter list yields after the filter and the cap.
fn filtered(tags: &[String]) -> Vec<String> {
    tags.iter()
        .filter(|tag| !tag.is_empty() && tag.len() <= 1_024)
        .take(32)
        .cloned()
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(100))]

    /// Property 11: notes matches is a half-markdown threshold.
    // Feature: plugin-runtime, Property 11: Notes matches is a half-md threshold
    #[test]
    fn notes_matches_is_a_half_md_threshold(
        sample in proptest::collection::vec(any::<bool>(), 0..40),
    ) {
        let score = notes_support::score(&sample);
        let markdown = sample.iter().filter(|markdown| **markdown).count();
        let expected = if !sample.is_empty() && markdown * 2 >= sample.len() {
            Some(60.0)
        } else {
            None
        };
        prop_assert_eq!(score, expected, "sample = {:?}", sample);
    }

    /// Property 12: the scraper never raises and conforms to its field types.
    // Feature: plugin-runtime, Property 12: Notes scraper never raises and conforms to its field types
    #[test]
    fn scraper_never_raises_and_conforms_to_field_types(
        document in prop_oneof![
            proptest::collection::vec(any::<u8>(), 0..9_000),
            (
                proptest::option::of("[ -~]{0,24}"),
                proptest::collection::vec("[ -~]{0,24}", 0..6),
                proptest::collection::vec(any::<u8>(), 0..2_000),
                any::<bool>(),
                any::<bool>(),
            ).prop_map(|(title, tags, body, bom, crlf)| {
                let nl = if crlf { "\r\n" } else { "\n" };
                let mut doc = String::new();
                if bom {
                    doc.push('\u{feff}');
                }
                if title.is_some() || !tags.is_empty() {
                    doc.push_str("---");
                    doc.push_str(nl);
                    if let Some(title) = title {
                        doc.push_str("title: ");
                        doc.push_str(&title);
                        doc.push_str(nl);
                    }
                    if !tags.is_empty() {
                        doc.push_str("tags: [");
                        doc.push_str(&tags.join(", "));
                        doc.push(']');
                        doc.push_str(nl);
                    }
                    doc.push_str("---");
                    doc.push_str(nl);
                }
                doc.push_str(&String::from_utf8_lossy(&body));
                doc.into_bytes()
            }),
        ],
    ) {
        let files: [(&str, &[u8]); 1] = [("note.md", document.as_slice())];
        let mut page = notes_support::scrape(&files);
        page.settle();

        let fields = page.fields_of("note.md");
        for key in fields.keys() {
            prop_assert!(
                matches!(key.as_str(), "title" | "tags" | "excerpt"),
                "an undeclared field {key:?} was kept"
            );
        }
        if let Some(title) = fields.get("title") {
            let title = notes_support::string_of(title).expect("a title is valid UTF-8");
            prop_assert!(!title.is_empty(), "a returned title is non-empty");
        }
        if let Some(excerpt) = fields.get("excerpt") {
            let excerpt = notes_support::string_of(excerpt).expect("an excerpt is valid UTF-8");
            prop_assert!(!excerpt.is_empty());
            prop_assert!(excerpt.len() <= 1_024, "the excerpt is at most 1 KiB");
        }
        if let Some(tags) = fields.get("tags") {
            let tags = notes_support::list_of(tags);
            prop_assert!(tags.len() <= 32, "at most 32 tags");
            for tag in tags {
                prop_assert!(!tag.is_empty(), "an empty tag is dropped");
                prop_assert!(tag.len() <= 1_024, "an oversize tag is dropped");
            }
        }
        prop_assert!(
            page.diagnostics().is_empty(),
            "the scraper recorded a diagnostic: {:?}",
            page.diagnostics()
        );
        prop_assert_eq!(
            page.runtime.test_worker_stats(&page.plugin).expect("stats").run,
            1,
            "the scraper ran once"
        );
    }

    /// Property 13: the tag spellings are equivalent.
    // Feature: plugin-runtime, Property 13: Tag spellings are equivalent
    #[test]
    fn tag_spellings_are_equivalent(
        title in "[A-Za-z0-9 ]{0,12}",
        tags in proptest::collection::vec("[A-Za-z0-9_-]{0,6}", 0..=5),
    ) {
        let mut documents: Vec<(String, Vec<u8>)> = Vec::new();
        let inline = format!(
            "---\ntitle: {title}\ntags: [{}]\n---\nbody\n",
            tags.join(", ")
        );
        documents.push(("inline.md".to_owned(), inline.into_bytes()));
        let block = block_tag_document(&tags, Some(&title));
        documents.push(("block.md".to_owned(), block));
        let scalar = tags.len() <= 1;
        if scalar {
            let only = tags.first().cloned().unwrap_or_default();
            let document = format!("---\ntitle: {title}\ntags: {only}\n---\nbody\n");
            documents.push(("scalar.md".to_owned(), document.into_bytes()));
        }

        let files: Vec<(&str, &[u8])> = documents
            .iter()
            .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
            .collect();
        let entries: Vec<(&str, engine_core::EntryKind)> = documents
            .iter()
            .map(|(name, _)| (name.as_str(), engine_core::EntryKind::File))
            .collect();
        let mut page = notes_support::open(&files, &entries);
        page.settle();

        let expected_title = title.trim();
        let expected_tags = filtered(&tags);
        let (inline_title, inline_tags) = text_fields(&page, "inline.md");
        let (block_title, block_tags) = text_fields(&page, "block.md");
        prop_assert_eq!(&block_title, &inline_title, "the title is the same in both spellings");
        prop_assert_eq!(&block_tags, &inline_tags, "inline and block list agree");
        prop_assert_eq!(&inline_tags, &expected_tags);
        let expected_title = if expected_title.is_empty() {
            None
        } else {
            Some(expected_title.to_owned())
        };
        prop_assert_eq!(&inline_title, &expected_title);
        if scalar {
            let (scalar_title, scalar_tags) = text_fields(&page, "scalar.md");
            prop_assert_eq!(&scalar_title, &inline_title);
            prop_assert_eq!(&scalar_tags, &expected_tags, "the scalar spelling is one tag");
        }
    }

    /// Property 14: CRLF and a BOM do not change the fields.
    // Feature: plugin-runtime, Property 14: CRLF and BOM do not change the fields
    #[test]
    fn crlf_and_bom_do_not_change_the_fields(
        bytes in proptest::collection::vec(any::<u8>(), 0..4_096),
    ) {
        let mut plain: Vec<u8> = bytes.into_iter().filter(|byte| *byte != b'\r').collect();
        if plain.starts_with(&[0xEF, 0xBB, 0xBF]) {
            plain.drain(0..3);
        }
        let mut crlf = Vec::with_capacity(plain.len() * 2);
        for byte in &plain {
            if *byte == b'\n' {
                crlf.push(b'\r');
            }
            crlf.push(*byte);
        }
        let mut with_bom = vec![0xEF, 0xBB, 0xBF];
        with_bom.extend_from_slice(&plain);

        let documents = [
            ("plain.md".to_owned(), plain),
            ("crlf.md".to_owned(), crlf),
            ("bom.md".to_owned(), with_bom),
        ];
        let files: Vec<(&str, &[u8])> = documents
            .iter()
            .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
            .collect();
        let entries: Vec<(&str, engine_core::EntryKind)> = documents
            .iter()
            .map(|(name, _)| (name.as_str(), engine_core::EntryKind::File))
            .collect();
        let mut page = notes_support::open(&files, &entries);
        page.settle();

        let plain_fields = page.fields_of("plain.md");
        prop_assert_eq!(page.fields_of("crlf.md"), plain_fields.clone());
        prop_assert_eq!(page.fields_of("bom.md"), plain_fields);
        prop_assert!(
            page.diagnostics().is_empty(),
            "no diagnostic: {:?}",
            page.diagnostics()
        );
    }

    /// Property 15: the tag list is filtered, not truncated, and capped at 32.
    // Feature: plugin-runtime, Property 15: Tag list is filtered, not truncated, and capped at 32
    #[test]
    fn tag_list_is_filtered_not_truncated_and_capped(
        lengths in proptest::collection::vec(0usize..=1_100, 0..=40),
    ) {
        let tags: Vec<String> = lengths
            .iter()
            .map(|length| {
                if *length == 0 {
                    String::new()
                } else {
                    format!("{}Z", "a".repeat(*length - 1))
                }
            })
            .collect();
        let document = block_tag_document(&tags, None);
        // The scraper reads at most 8 KiB, so only a front matter that closes
        // inside the read counts; otherwise the closing marker is absent and
        // the whole read is body (Requirement 21.8).
        let read = &document[..document.len().min(8_192)];
        let text = String::from_utf8_lossy(read);
        let mut lines = text.split('\n');
        let closes = lines.next() == Some("---") && lines.any(|line| line == "---");
        let expected = if closes { filtered(&tags) } else { Vec::new() };

        let files: [(&str, &[u8]); 1] = [("tags.md", document.as_slice())];
        let mut page = notes_support::scrape(&files);
        page.settle();

        let (_, actual, _) = fields_of(&page, "tags.md");
        prop_assert_eq!(actual, expected);
    }

    /// Property 16: a title is present only when it is non-empty.
    // Feature: plugin-runtime, Property 16: Title is present only when non-empty
    #[test]
    fn title_is_present_only_when_non_empty(
        value in "[A-Za-z0-9 '\"]{0,12}",
    ) {
        let document = format!("---\ntitle: {value}\n---\nbody\n");
        let files: [(&str, &[u8]); 1] = [("title.md", document.as_bytes())];
        let mut page = notes_support::scrape(&files);
        page.settle();

        let (title, _, _) = fields_of(&page, "title.md");
        let expected = cleaned_title(&value);
        let expected = if expected.is_empty() { None } else { Some(expected) };
        prop_assert_eq!(title, expected);
        if let Some(title) = page.fields_of("title.md").get("title") {
            let title = notes_support::string_of(title).expect("a title is valid UTF-8");
            prop_assert!(!title.is_empty());
        }
    }

    /// Property 17: by-tag grouping partitions the tagged entries.
    // Feature: plugin-runtime, Property 17: By-tag grouping partitions the tagged entries
    #[test]
    fn by_tag_grouping_partitions_the_tagged_entries(
        tag_lists in proptest::collection::vec(
            proptest::collection::vec("[a-z0-9]{1,8}", 0..=4),
            1..=6,
        ),
    ) {
        let documents: Vec<(String, Vec<u8>)> = tag_lists
            .iter()
            .enumerate()
            .map(|(index, tags)| {
                (
                    format!("note{index}.md"),
                    block_tag_document(tags, None),
                )
            })
            .collect();
        let files: Vec<(&str, &[u8])> = documents
            .iter()
            .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
            .collect();
        let entries: Vec<(&str, engine_core::EntryKind)> = documents
            .iter()
            .map(|(name, _)| (name.as_str(), engine_core::EntryKind::File))
            .collect();
        let mut page = notes_support::open(&files, &entries);
        let settled = page.settle();

        let view_model::node::ViewNode::Column(column) = &settled.node else {
            prop_assert!(false, "the cards view returns a column");
            return Ok(());
        };
        let view_model::node::ViewNode::Grid(grid) =
            column.children.get(1).expect("the grid child")
        else {
            prop_assert!(false, "the cards view returns a grid");
            return Ok(());
        };
        let groups = grid.groups.as_ref().expect("the by-tag state always passes groups");

        let plugin_ids: Vec<String> = groups.iter().map(|group| group.id.clone()).collect();
        let mut sorted = plugin_ids.clone();
        sorted.sort();
        prop_assert_eq!(&plugin_ids, &sorted, "group ids ascend in byte order");
        for group in groups {
            prop_assert_eq!(&group.title, &group.id, "the tag text is the title");
        }

        let ids = page.entry_ids();
        let displayed: Vec<view_model::action::SessionId> = (0..tag_lists.len())
            .map(|index| ids[&format!("note{index}.md")].clone().into())
            .collect();
        let (resolved, duplicates) = view_model::group::resolve(&displayed, groups);
        prop_assert!(duplicates.is_empty(), "no entry is in two groups");

        let mut untagged = 0;
        for (index, tags) in tag_lists.iter().enumerate() {
            let id = &displayed[index];
            let count = resolved.iter().filter(|group| group.ids.contains(id)).count();
            prop_assert_eq!(count, 1, "each entry is in exactly one resolved group");
            let group = resolved
                .iter()
                .find(|group| group.ids.contains(id))
                .expect("the resolved group");
            let first = tags.iter().min();
            match first {
                Some(first) => {
                    prop_assert_eq!(
                        &group.title, first,
                        "the entry is in the group of its first tag in byte order"
                    );
                }
                None => {
                    untagged += 1;
                    prop_assert_eq!(&group.title, "Other", "an untagged entry is in Other");
                }
            }
        }
        if untagged > 0 {
            prop_assert_eq!(
                resolved.last().map(|group| group.title.as_str()),
                Some("Other"),
                "Other is the trailing group"
            );
        }
    }
}

/// The title the scraper should return for a generated front matter value.
fn cleaned_title(value: &str) -> String {
    let mut text = value.trim();
    let bytes = text.as_bytes();
    if bytes.len() >= 2 {
        let first = bytes[0];
        let last = bytes[bytes.len() - 1];
        if (first == b'"' && last == b'"') || (first == b'\'' && last == b'\'') {
            text = text[1..text.len() - 1].trim();
        }
    }
    text.to_owned()
}
