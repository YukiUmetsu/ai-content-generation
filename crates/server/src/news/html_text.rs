//! Small HTML helpers on html5ever. Page text is untrusted: it is parsed into a
//! tree and read as text, never executed or interpreted.

use std::time::{Duration, Instant};

use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::{
    ParseOpts, QualName, local_name, ns, parse_document as parse_html_document, parse_fragment,
};
use markup5ever_rcdom::{Handle, NodeData, RcDom};

pub fn parse_document(html: &str) -> RcDom {
    parse_html_document(RcDom::default(), ParseOpts::default()).one(html)
}

/// Why a guarded parse stopped before finishing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardStop {
    TooDeep,
    TooSlow,
}

impl GuardStop {
    /// Stable short name for storage and reports.
    pub fn reason(self) -> &'static str {
        match self {
            Self::TooDeep => "too-deep",
            Self::TooSlow => "too-slow",
        }
    }
}

const GUARD_CHUNK_BYTES: usize = 8 * 1024;

/// Whether any node of the built tree is deeper than `max_depth`. The walk is
/// iterative and stops at the first node past the limit.
fn tree_deeper_than(root: &Handle, max_depth: u32) -> bool {
    let mut stack = vec![(root.clone(), 0u32)];
    while let Some((node, depth)) = stack.pop() {
        if depth > max_depth {
            return true;
        }
        stack.extend(children(&node).into_iter().map(|c| (c, depth + 1)));
    }
    false
}

/// Parse a document while measuring the tree html5ever actually builds. html5ever's
/// tree builder costs roughly quadratic time in nesting depth, and no scan of the
/// tags can predict its tree (implied end tags, adoption agency, foreign content),
/// so the page is fed in chunks of at most 8 KB and the real depth is checked after
/// each. Stops with `TooDeep` past `max_depth` or `TooSlow` past `budget`; a chunk
/// adds at most a few thousand levels, so the work between checks stays small.
pub fn parse_document_guarded(
    html: &str,
    max_depth: u32,
    budget: Duration,
) -> Result<RcDom, GuardStop> {
    let started = Instant::now();
    let mut parser = parse_html_document(RcDom::default(), ParseOpts::default());
    let mut rest = html;
    while !rest.is_empty() {
        let mut cut = GUARD_CHUNK_BYTES.min(rest.len());
        while !rest.is_char_boundary(cut) {
            cut -= 1;
        }
        let (chunk, tail) = rest.split_at(cut);
        rest = tail;
        parser.process(StrTendril::from_slice(chunk));
        if tree_deeper_than(&parser.tokenizer.sink.sink.document, max_depth) {
            return Err(GuardStop::TooDeep);
        }
        if started.elapsed() > budget {
            return Err(GuardStop::TooSlow);
        }
    }
    let dom = parser.finish();
    if tree_deeper_than(&dom.document, max_depth) {
        return Err(GuardStop::TooDeep);
    }
    if started.elapsed() > budget {
        return Err(GuardStop::TooSlow);
    }
    Ok(dom)
}

/// The text of an HTML fragment: tags removed, entities decoded, `script` and
/// `style` text dropped, whitespace collapsed to single spaces and trimmed.
pub fn parse_fragment_text(html: &str) -> String {
    let context = QualName::new(None, ns!(html), local_name!("body"));
    let dom = parse_fragment(
        RcDom::default(),
        ParseOpts::default(),
        context,
        Vec::new(),
        false,
    )
    .one(html);
    let mut text = String::new();
    collect_text(&dom.document, &mut text);
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn collect_text(root: &Handle, out: &mut String) {
    // An explicit stack: hostile input can nest thousands of elements deep.
    let mut stack = vec![root.clone()];
    while let Some(node) = stack.pop() {
        match &node.data {
            NodeData::Text { contents } => {
                out.push_str(&contents.borrow());
                // Adjacent blocks must not run their words together.
                out.push(' ');
            }
            NodeData::Element { name, .. } if matches!(&*name.local, "script" | "style") => {}
            _ => stack.extend(children(&node).into_iter().rev()),
        }
    }
}

/// Child handles in document order. Later element walkers build on this.
pub(crate) fn children(node: &Handle) -> Vec<Handle> {
    node.children.borrow().clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_are_separated_and_entities_decoded() {
        assert_eq!(parse_fragment_text("<p>a</p><p>b &amp; c</p>"), "a b & c");
    }

    #[test]
    fn script_and_style_text_is_dropped() {
        assert_eq!(parse_fragment_text("<script>x</script>t"), "t");
        assert_eq!(parse_fragment_text("<style>p{}</style>t<b>u</b>"), "t u");
    }

    #[test]
    fn japanese_with_nbsp_and_newlines_collapses() {
        assert_eq!(
            parse_fragment_text("<p>生成AIの\n新モデル&nbsp;&nbsp;が\r\n発表</p>\n\n<p>続報</p>"),
            "生成AIの 新モデル が 発表 続報"
        );
    }

    #[test]
    fn deeply_nested_input_is_walked_and_dropped_without_overflowing_the_stack() {
        // Deep enough to overflow a recursive walk on a 2 MB test thread, yet
        // small enough that html5ever (quadratic in depth) stays fast. The
        // test proves there is no stack overflow; it does not time the walk,
        // because a busy machine makes any wall-clock limit flaky.
        let html = format!("{}deep", "<div>".repeat(8_000));
        assert_eq!(parse_fragment_text(&html), "deep");
        drop(parse_document(&html));
    }

    #[test]
    fn document_parses_to_a_tree() {
        let dom = parse_document("<html><body><p>hi</p></body></html>");
        let mut text = String::new();
        collect_text(&dom.document, &mut text);
        assert_eq!(text.trim(), "hi");
    }
}
