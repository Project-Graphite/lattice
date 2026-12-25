pub type Node<'a> = roxmltree::Node<'a, 'a>;

const UNDERSTOOD: [&str; 12] = [
    "wps", "wpg", "wpc", "wp14", "w14", "w15", "a14", "p14", "c14", "x14", "v2", "a16",
];

pub fn parse(text: &str) -> Option<roxmltree::Document<'_>> {
    roxmltree::Document::parse(text).ok()
}

pub fn name<'a>(node: Node<'a>) -> &'a str {
    node.tag_name().name()
}

pub fn kids<'a>(node: impl Into<Option<Node<'a>>>) -> std::vec::IntoIter<Node<'a>> {
    let mut found = Vec::new();
    for kid in node.into().into_iter().flat_map(|node| node.children()) {
        if name(kid) == "AlternateContent" {
            let choice = kid
                .children()
                .find(|part| {
                    name(*part) == "Choice"
                        && part.attribute("Requires").is_some_and(|needed| {
                            needed
                                .split_whitespace()
                                .all(|needed| UNDERSTOOD.contains(&needed))
                        })
                })
                .or_else(|| kid.children().find(|part| name(*part) == "Fallback"));
            found.extend(kids(choice));
        } else if kid.is_element() {
            found.push(kid);
        }
    }
    found.into_iter()
}

pub fn named<'a>(
    node: impl Into<Option<Node<'a>>>,
    wanted: &str,
) -> impl Iterator<Item = Node<'a>> {
    kids(node).filter(move |kid| name(*kid) == wanted)
}

pub fn kid<'a>(node: impl Into<Option<Node<'a>>>, wanted: &str) -> Option<Node<'a>> {
    node.into()?
        .children()
        .find(|kid| kid.is_element() && name(*kid) == wanted)
}

pub fn under<'a>(node: impl Into<Option<Node<'a>>>, path: &[&str]) -> Option<Node<'a>> {
    path.iter().fold(node.into(), |node, name| kid(node, name))
}

pub fn find<'a>(node: impl Into<Option<Node<'a>>>, wanted: &str) -> Option<Node<'a>> {
    node.into()?
        .descendants()
        .find(|node| node.is_element() && name(*node) == wanted)
}

fn is_link(attribute: &roxmltree::Attribute) -> bool {
    attribute
        .namespace()
        .is_some_and(|namespace| namespace.ends_with("/relationships"))
}

pub fn attr<'a>(node: impl Into<Option<Node<'a>>>, wanted: &str) -> Option<&'a str> {
    node.into()?
        .attributes()
        .find(|attribute| attribute.name() == wanted && !is_link(attribute))
        .map(|attribute| attribute.value())
}

pub fn link<'a>(node: impl Into<Option<Node<'a>>>, wanted: &str) -> Option<&'a str> {
    node.into()?
        .attributes()
        .find(|attribute| attribute.name() == wanted && is_link(attribute))
        .map(|attribute| attribute.value())
}

pub fn val<'a>(node: impl Into<Option<Node<'a>>>, wanted: &str) -> Option<&'a str> {
    attr(kid(node, wanted), "val")
}

pub fn numeric<'a, T: std::str::FromStr>(
    node: impl Into<Option<Node<'a>>>,
    wanted: &str,
) -> Option<T> {
    attr(node, wanted)?.parse().ok()
}

pub fn valued<'a, T: std::str::FromStr>(
    node: impl Into<Option<Node<'a>>>,
    wanted: &str,
) -> Option<T> {
    numeric(kid(node, wanted), "val")
}

pub fn is_on(value: Option<&str>) -> bool {
    !matches!(value, Some("0" | "false" | "off" | "none"))
}

pub fn is_set<'a>(node: impl Into<Option<Node<'a>>>, wanted: &str) -> bool {
    attr(node, wanted).is_some_and(|on| is_on(Some(on)))
}

pub fn flag<'a>(node: impl Into<Option<Node<'a>>>, wanted: &str) -> Option<bool> {
    kid(node, wanted).map(|node| is_on(attr(node, "val")))
}

pub fn inner_text<'a>(node: impl Into<Option<Node<'a>>>) -> String {
    node.into()
        .into_iter()
        .flat_map(|node| node.descendants())
        .filter(Node::is_text)
        .filter_map(|node| node.text())
        .collect()
}

pub fn words(node: Node) -> String {
    node.descendants()
        .filter(|node| name(*node) == "t")
        .map(inner_text)
        .collect()
}

pub fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if c.is_control() && !matches!(c, '\n' | '\t') => {}
            c => out.push(c),
        }
    }
}

pub fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    escape(text, &mut out);
    out
}

pub fn lined(under: bool, strike: bool) -> &'static str {
    match (under, strike) {
        (true, true) => "text-decoration:underline line-through;",
        (true, false) => "text-decoration:underline;",
        (false, true) => "text-decoration:line-through;",
        _ => "",
    }
}

pub fn font(name: &str) -> String {
    let name = name
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
        .collect::<String>();
    let lower = name.to_lowercase();
    let general = if [
        "times", "georgia", "garamond", "cambria", "roman", "serif", "book",
    ]
    .iter()
    .any(|kind| lower.contains(kind))
        && !lower.contains("sans")
    {
        "serif"
    } else if ["courier", "consol", "mono"]
        .iter()
        .any(|kind| lower.contains(kind))
    {
        "monospace"
    } else {
        "sans-serif"
    };
    format!("font-family:'{name}',{general};")
}

pub fn safe_link(target: &str) -> Option<&str> {
    let lower = target.trim_start().to_lowercase();
    ["http://", "https://", "mailto:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
        .then_some(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_content_is_used_only_when_it_is_understood() {
        let text = r#"<a xmlns:mc="m"><mc:AlternateContent><mc:Choice Requires="wps"><new/></mc:Choice>
            <mc:Fallback><old/></mc:Fallback></mc:AlternateContent><mc:AlternateContent>
            <mc:Choice Requires="cx1"><new/></mc:Choice><mc:Fallback><old/></mc:Fallback></mc:AlternateContent></a>"#;
        let document = parse(text).unwrap();
        let names = kids(document.root_element()).map(name).collect::<Vec<_>>();
        assert_eq!(names, ["new", "old"]);
    }

    #[test]
    fn nothing_in_a_document_can_become_markup() {
        assert_eq!(escaped("<b a='1'>&\u{1}"), "&lt;b a=&#39;1&#39;&gt;&amp;");
        assert_eq!(safe_link("javascript:alert(1)"), None);
        assert!(!font("a';background:url(x)").contains("url("));
    }
}
