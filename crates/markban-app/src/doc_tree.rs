//! The pure logic behind the foldable docs tree: which docs are shown, which rows reserve a
//! chevron slot, how many docs a folded row hides, and which docs are open by default.

use std::collections::{BTreeMap, BTreeSet};

use markban_core::view::DocSummary;

/// A row is indented at most this many levels; deeper docs line up with this level.
pub const MAX_INDENT: usize = 4;

/// One visible row of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row<'a> {
    pub doc: &'a DocSummary,
    /// How many levels the row is indented (capped at [`MAX_INDENT`]).
    pub indent: usize,
    pub has_children: bool,
    /// Whether the doc's children are shown; always false without children.
    pub open: bool,
    /// How many docs are nested below this one at any depth.
    pub count: usize,
    /// Whether the row reserves room for a chevron: some doc of its sibling group has children.
    pub slot: bool,
}

/// The ids of the docs above `id`, outermost first; empty for a top-level or unknown doc.
pub fn ancestors(docs: &[DocSummary], id: &str) -> Vec<String> {
    ancestors_in(&parent_map(docs), id)
        .into_iter()
        .map(str::to_string)
        .collect()
}

/// Doc id to its `parent` key.
fn parent_map(docs: &[DocSummary]) -> BTreeMap<&str, Option<&str>> {
    docs.iter()
        .map(|d| (d.id.as_str(), d.parent.as_deref()))
        .collect()
}

/// [`ancestors`] over a prebuilt parent map.
fn ancestors_in<'a>(parents: &BTreeMap<&'a str, Option<&'a str>>, id: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut cursor = parents.get(id).copied().flatten();
    // The bound stops a parent cycle from looping.
    while let Some(parent) = cursor {
        if out.len() > parents.len() || !parents.contains_key(parent) {
            break;
        }
        out.push(parent);
        cursor = parents.get(parent).copied().flatten();
    }
    out.reverse();
    out
}

/// Whether crumb `index` of `len` is hidden on a phone, where a path of more than two crumbs shows
/// only its first and last.
pub fn crumb_is_middle(len: usize, index: usize) -> bool {
    len > 2 && index != 0 && index + 1 != len
}

/// The rows to draw for `docs` (in docs-list order, parents before children) when the docs in
/// `open` are unfolded. A doc below a folded or hidden parent is left out.
pub fn rows<'a>(docs: &'a [DocSummary], open: &BTreeSet<String>) -> Vec<Row<'a>> {
    let ids: BTreeSet<&str> = docs.iter().map(|d| d.id.as_str()).collect();
    // A doc whose parent is unknown counts as top-level.
    let parent_of = |d: &'a DocSummary| d.parent.as_deref().filter(|p| ids.contains(p));
    let parents = parent_map(docs);
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut with_children: BTreeSet<&str> = BTreeSet::new();
    let mut slot_groups: BTreeSet<Option<&str>> = BTreeSet::new();
    for doc in docs {
        if let Some(parent) = parent_of(doc) {
            with_children.insert(parent);
        }
    }
    for doc in docs {
        if with_children.contains(doc.id.as_str()) {
            slot_groups.insert(parent_of(doc));
        }
        for ancestor in ancestors_in(&parents, &doc.id) {
            *counts.entry(ancestor).or_insert(0) += 1;
        }
    }
    let mut shown: BTreeSet<&str> = BTreeSet::new();
    let mut out = Vec::new();
    for doc in docs {
        let parent = parent_of(doc);
        let visible = parent.is_none_or(|p| shown.contains(p) && open.contains(p));
        if !visible {
            continue;
        }
        shown.insert(doc.id.as_str());
        let has_children = with_children.contains(doc.id.as_str());
        out.push(Row {
            doc,
            indent: doc.depth.min(MAX_INDENT),
            has_children,
            open: has_children && open.contains(&doc.id),
            count: counts.get(doc.id.as_str()).copied().unwrap_or(0),
            slot: slot_groups.contains(&parent),
        });
    }
    out
}

#[cfg(test)]
#[allow(clippy::expect_used)] // tests may expect
mod tests {
    use super::*;

    fn doc(id: &str, parent: Option<&str>, depth: usize) -> DocSummary {
        DocSummary {
            id: id.to_string(),
            title: id.to_string(),
            parent: parent.map(str::to_string),
            depth,
            excerpt: String::new(),
        }
    }

    /// a > (b > (c, d), e), f > g, h
    fn sample() -> Vec<DocSummary> {
        vec![
            doc("a", None, 0),
            doc("b", Some("a"), 1),
            doc("c", Some("b"), 2),
            doc("d", Some("b"), 2),
            doc("e", Some("a"), 1),
            doc("f", None, 0),
            doc("g", Some("f"), 1),
            doc("h", None, 0),
        ]
    }

    fn open(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(|s| (*s).to_string()).collect()
    }

    fn ids(rows: &[Row<'_>]) -> Vec<String> {
        rows.iter().map(|r| r.doc.id.clone()).collect()
    }

    #[test]
    fn ancestors_run_from_the_top_down() {
        let docs = sample();
        assert_eq!(ancestors(&docs, "c"), vec!["a", "b"]);
        assert_eq!(ancestors(&docs, "a"), Vec::<String>::new());
        assert_eq!(ancestors(&docs, "nope"), Vec::<String>::new());
    }

    #[test]
    fn ancestors_survive_a_parent_cycle() {
        let docs = vec![doc("x", Some("y"), 0), doc("y", Some("x"), 0)];
        assert!(ancestors(&docs, "x").len() <= docs.len() + 1);
    }

    #[test]
    fn folded_tree_shows_only_top_level_docs() {
        let docs = sample();
        let rows = rows(&docs, &BTreeSet::new());
        assert_eq!(ids(&rows), ["a", "f", "h"]);
    }

    #[test]
    fn opening_the_path_to_a_doc_shows_it_and_its_siblings() {
        let docs = sample();
        let rows = rows(&docs, &open(&["a", "b"]));
        assert_eq!(ids(&rows), ["a", "b", "c", "d", "e", "f", "h"]);
    }

    #[test]
    fn an_open_doc_below_a_folded_parent_stays_hidden() {
        let docs = sample();
        let rows = rows(&docs, &open(&["b"]));
        assert_eq!(ids(&rows), ["a", "f", "h"]);
    }

    #[test]
    fn counts_include_all_descendants_and_open_state_needs_children() {
        let docs = sample();
        let rows = rows(&docs, &open(&["a", "h"]));
        let by = |id: &str| rows.iter().find(|r| r.doc.id == id).cloned();
        let a = by("a").expect("a");
        assert_eq!((a.count, a.has_children, a.open), (4, true, true));
        let b = by("b").expect("b");
        assert_eq!((b.count, b.open), (2, false));
        let h = by("h").expect("h");
        assert_eq!((h.count, h.has_children, h.open), (0, false, false));
    }

    #[test]
    fn a_chevron_slot_is_reserved_per_sibling_group() {
        let docs = sample();
        let rows = rows(&docs, &open(&["a", "b", "f"]));
        let slot = |id: &str| rows.iter().find(|r| r.doc.id == id).map(|r| r.slot);
        // Top level: a and f have children.
        assert_eq!(slot("h"), Some(true));
        // Children of a: b has children, e does not; both keep the slot.
        assert_eq!((slot("b"), slot("e")), (Some(true), Some(true)));
        // Children of b are leaves only: no slot.
        assert_eq!((slot("c"), slot("d")), (Some(false), Some(false)));
        // Children of f are leaves only.
        assert_eq!(slot("g"), Some(false));
    }

    #[test]
    fn only_the_inner_crumbs_of_a_long_path_are_middle() {
        let mid: Vec<bool> = (0..4).map(|i| crumb_is_middle(4, i)).collect();
        assert_eq!(mid, [false, true, true, false]);
        assert!(!crumb_is_middle(2, 0) && !crumb_is_middle(2, 1));
        assert!(crumb_is_middle(3, 1));
    }

    #[test]
    fn indent_is_capped() {
        let docs = vec![doc("r", None, 0), doc("deep", Some("r"), 9)];
        let rows = rows(&docs, &open(&["r"]));
        assert_eq!(rows.get(1).map(|r| r.indent), Some(MAX_INDENT));
    }

    #[test]
    fn an_unknown_parent_counts_as_top_level() {
        let docs = vec![doc("lost", Some("gone"), 1)];
        let rows = rows(&docs, &BTreeSet::new());
        assert_eq!(ids(&rows), ["lost"]);
    }
}
