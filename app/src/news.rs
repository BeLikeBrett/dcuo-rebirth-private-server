//! What is new, for the first page. It is docs/NEWS.md, as it is on the project's page.

#[derive(PartialEq, Debug)]
pub struct Item {
    pub day: String,
    pub title: String,
    pub words: String,
}

/// `## Dec 24: Title`, then what there is to say about it.
pub fn items(text: &str) -> Vec<Item> {
    text.split("\n## ").skip(1).filter_map(|part| {
        let (head, words) = part.split_once('\n')?;
        let (day, title) = head.split_once(": ")?;
        Some(Item { day: day.into(), title: title.into(), words: words.split_whitespace().collect::<Vec<_>>().join(" ") })
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_news() {
        let list = items("# News\n\n## Dec 24: One\nA b\nc.\n\n## Dec 23: Two\nD.\n");
        assert_eq!(list, [Item { day: "Dec 24".into(), title: "One".into(), words: "A b c.".into() }, Item { day: "Dec 23".into(), title: "Two".into(), words: "D.".into() }]);
        assert!(items(include_str!("../../docs/NEWS.md")).len() > 3);
    }
}
