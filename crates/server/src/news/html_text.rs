//! Small HTML helpers on html5ever. Page text is untrusted: it is parsed into a
//! tree and read as text, never executed or interpreted.

use html5ever::tendril::TendrilSink;
use html5ever::{
    ParseOpts, QualName, local_name, ns, parse_document as parse_html_document, parse_fragment,
};
use markup5ever_rcdom::{Handle, NodeData, RcDom};

pub fn parse_document(html: &str) -> RcDom {
    parse_html_document(RcDom::default(), ParseOpts::default()).one(html)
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

fn collect_text(node: &Handle, out: &mut String) {
    match &node.data {
        NodeData::Text { contents } => {
            out.push_str(&contents.borrow());
            // Adjacent blocks must not run their words together.
            out.push(' ');
        }
        NodeData::Element { name, .. } if matches!(&*name.local, "script" | "style") => {}
        _ => {
            for child in children(node) {
                collect_text(&child, out);
            }
        }
    }
}

/// Child handles in document order. Later element walkers build on this.
fn children(node: &Handle) -> Vec<Handle> {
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
    fn document_parses_to_a_tree() {
        let dom = parse_document("<html><body><p>hi</p></body></html>");
        let mut text = String::new();
        collect_text(&dom.document, &mut text);
        assert_eq!(text.trim(), "hi");
    }
}
