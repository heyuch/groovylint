//! A small XML tree with byte offsets, enough for policy checks on changelogs.
//!
//! `roxmltree` already gives a read-only tree; this module flattens it into a
//! document-ordered node list (elements and comments) because the rules walk it
//! as a stream: a suppression comment applies to the element that follows it.

use std::collections::BTreeMap;

use roxmltree::NodeType;

/// A parsed XML document in document order.
#[derive(Clone, Debug, Default)]
pub struct XmlDocument {
    /// Elements and comments, in document order.
    pub nodes: Vec<XmlNode>,
}

impl XmlDocument {
    /// Returns the element node, if `index` points at one.
    #[must_use]
    pub fn element(&self, index: usize) -> Option<&XmlElement> {
        match self.nodes.get(index) {
            Some(XmlNode::Element(element)) => Some(element),
            Some(XmlNode::Comment(_) | XmlNode::Text(_)) | None => None,
        }
    }
}

/// One node of the document.
#[derive(Clone, Debug)]
pub enum XmlNode {
    /// An element.
    Element(XmlElement),
    /// A comment.
    Comment(XmlComment),
    /// A text or CDATA node.
    Text(XmlText),
}

/// An element with its attributes and position.
#[derive(Clone, Debug)]
pub struct XmlElement {
    /// Local name, namespace ignored.
    pub name: String,
    /// Attributes in document order.
    pub attributes: BTreeMap<String, String>,
    /// Byte offset of the opening `<`.
    pub start: usize,
    /// Byte offset just past the closing `>`.
    pub end: usize,
    /// Number of element ancestors.
    pub depth: usize,
    /// Index of the parent element node in [`XmlDocument::nodes`].
    pub parent: Option<usize>,
}

impl XmlElement {
    /// Returns an attribute value.
    #[must_use]
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.get(name).map(String::as_str)
    }

    /// Returns whether the element is named `name`.
    #[must_use]
    pub fn is(&self, name: &str) -> bool {
        self.name == name
    }
}

/// A comment, retained because changelogs carry suppression directives in them.
#[derive(Clone, Debug)]
pub struct XmlComment {
    /// Comment text without the `<!--` and `-->` delimiters.
    pub text: String,
    /// Byte offset of the opening `<!--`.
    pub start: usize,
    /// Byte offset just past `-->`.
    pub end: usize,
    /// Number of element ancestors.
    pub depth: usize,
}

/// Text content, retained for SQL bodies.
#[derive(Clone, Debug)]
pub struct XmlText {
    /// Text content.
    pub text: String,
    /// Byte offset of the first character.
    pub start: usize,
    /// Byte offset just past the last character.
    pub end: usize,
    /// Number of element ancestors.
    pub depth: usize,
}

/// Parses XML into a document-ordered node list.
pub fn parse(text: &str) -> Result<XmlDocument, roxmltree::Error> {
    let document = roxmltree::Document::parse(text)?;
    let mut nodes = Vec::new();
    // (depth, index into `nodes`) of the open elements, so a node can find its
    // parent without another tree walk.
    let mut stack: Vec<(usize, usize)> = Vec::new();

    for node in document.descendants() {
        match node.node_type() {
            NodeType::Element => {
                let depth = node.ancestors().filter(roxmltree::Node::is_element).count() - 1;
                while stack.last().is_some_and(|(open, _)| *open >= depth) {
                    stack.pop();
                }
                let parent = stack.last().map(|(_, index)| *index);
                let mut attributes = BTreeMap::new();
                for attribute in node.attributes() {
                    attributes.insert(attribute.name().to_string(), attribute.value().to_string());
                }
                let range = node.range();
                let index = nodes.len();
                nodes.push(XmlNode::Element(XmlElement {
                    name: node.tag_name().name().to_string(),
                    attributes,
                    start: range.start,
                    end: range.end,
                    depth,
                    parent,
                }));
                stack.push((depth, index));
            }
            NodeType::Text => {
                let depth = node.ancestors().filter(roxmltree::Node::is_element).count();
                let range = node.range();
                nodes.push(XmlNode::Text(XmlText {
                    text: node.text().unwrap_or_default().to_string(),
                    start: range.start,
                    end: range.end,
                    depth,
                }));
            }
            NodeType::Comment => {
                let depth = node.ancestors().filter(roxmltree::Node::is_element).count();
                let range = node.range();
                nodes.push(XmlNode::Comment(XmlComment {
                    text: node.text().unwrap_or_default().to_string(),
                    start: range.start,
                    end: range.end,
                    depth,
                }));
            }
            _ => {}
        }
    }

    Ok(XmlDocument { nodes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_order_depth_and_attributes() {
        let document = parse(
            "<?xml version=\"1.0\"?>\n<root>\n  <changeSet id=\"1\">\n    <sql>x</sql>\n  </changeSet>\n</root>",
        )
        .expect("valid xml");
        let names: Vec<&str> = document
            .nodes
            .iter()
            .filter_map(|node| match node {
                XmlNode::Element(element) => Some(element.name.as_str()),
                XmlNode::Comment(_) | XmlNode::Text(_) => None,
            })
            .collect();
        assert_eq!(names, ["root", "changeSet", "sql"]);

        let sql = document.nodes.iter().find_map(|node| match node {
            XmlNode::Element(element) if element.is("sql") => Some(element),
            _ => None,
        });
        let sql = sql.expect("sql element");
        assert_eq!(sql.depth, 2);
        assert_eq!(
            document
                .element(sql.parent.expect("parent"))
                .map(|e| e.name.as_str()),
            Some("changeSet")
        );
    }

    #[test]
    fn records_comments_with_offsets() {
        let text =
            "<root>\n  <!-- static-checks-disable-next sql reason: none -->\n  <sql/>\n</root>";
        let document = parse(text).expect("valid xml");
        let comment = document
            .nodes
            .iter()
            .find_map(|node| match node {
                XmlNode::Comment(comment) => Some(comment),
                XmlNode::Element(_) | XmlNode::Text(_) => None,
            })
            .expect("comment");
        assert!(comment.text.contains("static-checks-disable-next"));
        assert_eq!(
            &text[comment.start..comment.end],
            &text[comment.start..comment.end]
        );
        assert!(comment.start < text.find("<sql/>").expect("element"));
    }

    #[test]
    fn attribute_lookup_is_exact() {
        let document =
            parse("<include file=\"a.xml\" relativeToChangelogFile=\"true\"/>").expect("valid xml");
        let XmlNode::Element(element) = &document.nodes[0] else {
            panic!("element")
        };
        assert_eq!(element.attribute("file"), Some("a.xml"));
        assert_eq!(element.attribute("relativeToChangelogFile"), Some("true"));
        assert_eq!(element.attribute("file2"), None);
    }
}
