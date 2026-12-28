//! How a list is ordered and filtered. Shared by the window and the tool, so both show the
//! same thing.

use std::cmp::Ordering;

use crate::model::List;
use crate::store::Item;

/// Compares two optional values, with a missing one after any present one.
pub fn none_last<T: Ord>(a: Option<T>, b: Option<T>) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => a.cmp(&b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// The order a list is shown in before the user sorts it.
///
/// Todo: the soonest due date first, then the most urgent priority, then the oldest task.
/// Done and archive: the most recently completed or archived first.
pub fn default_order(list: List, a: &Item, b: &Item) -> Ordering {
    let (a, b) = (&a.task, &b.task);
    match list {
        List::Todo => none_last(a.due, b.due)
            .then_with(|| none_last(a.priority, b.priority))
            .then_with(|| none_last(a.id, b.id)),
        List::Done => b.done_on.cmp(&a.done_on).then_with(|| b.id.cmp(&a.id)),
        List::Archive => b.archived_on.cmp(&a.archived_on).then_with(|| b.id.cmp(&a.id)),
    }
}

/// Whether a task matches what was typed in the search box: every word must be in the title
/// or be one of the tags, in any case. A word that starts with `#` matches tags only.
pub fn matches(item: &Item, query: &str) -> bool {
    let title = item.task.title.to_lowercase();
    query.split_whitespace().all(|word| {
        let word = word.to_lowercase();
        match word.strip_prefix('#') {
            Some(tag) => item.task.tags.iter().any(|t| t.to_lowercase().starts_with(tag)),
            None => title.contains(&word) || item.task.tags.iter().any(|t| t.to_lowercase().contains(&word)),
        }
    })
}

/// Whether two tags are the same tag. Case does not count, so `#Work` is `#work`.
pub fn same_tag(a: &str, b: &str) -> bool {
    a.chars().flat_map(char::to_lowercase).eq(b.chars().flat_map(char::to_lowercase))
}

/// Whether a task has `tag`, given without its `#`.
pub fn has_tag(item: &Item, tag: &str) -> bool {
    item.task.tags.iter().any(|t| same_tag(t, tag))
}

/// The tags of `items` and how many tasks have each, in the order of the alphabet. A tag is
/// spelled as the first task that has it spells it.
pub fn tag_counts(items: &[Item]) -> Vec<(String, usize)> {
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for item in items {
        let tags = &item.task.tags;
        for (n, tag) in tags.iter().enumerate() {
            // A tag written twice on one task counts once.
            if tags[..n].iter().any(|earlier| same_tag(earlier, tag)) {
                continue;
            }
            match counts.iter_mut().find(|(known, _)| same_tag(known, tag)) {
                Some((_, count)) => *count += 1,
                None => counts.push((tag, 1)),
            }
        }
    }
    counts.sort_by_cached_key(|(tag, _)| tag.to_lowercase());
    counts.into_iter().map(|(tag, count)| (tag.to_string(), count)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::parse_task_line;

    fn item(line: &str) -> Item {
        Item {
            list: List::Todo,
            task: parse_task_line(line).unwrap(),
            raw: line.to_string(),
            line: 1,
            has_body: false,
        }
    }

    #[test]
    fn todo_is_ordered_by_due_then_priority_then_age() {
        let mut items = [
            item("- [ ] no date id:1"),
            item("- [ ] later P0 due:2027-02-01 id:2"),
            item("- [ ] soon, no priority due:2027-01-01 id:3"),
            item("- [ ] soon P2 due:2027-01-01 id:4"),
            item("- [ ] soon P0 due:2027-01-01 id:5"),
            item("- [ ] no date P1 id:6"),
        ];
        items.sort_by(|a, b| default_order(List::Todo, a, b));
        let ids: Vec<u32> = items.iter().filter_map(|item| item.task.id).collect();
        assert_eq!(ids, [5, 4, 3, 2, 6, 1]);
    }

    #[test]
    fn done_shows_the_latest_first() {
        let mut items = [
            item("- [x] old done:2026-01-01 id:1"),
            item("- [x] new done:2026-06-01 id:2"),
            item("- [x] same day done:2026-06-01 id:3"),
        ];
        items.sort_by(|a, b| default_order(List::Done, a, b));
        let ids: Vec<u32> = items.iter().filter_map(|item| item.task.id).collect();
        assert_eq!(ids, [3, 2, 1]);
    }

    #[test]
    fn search_matches_words_and_tags() {
        let task = item("- [ ] Book Flights for the offsite #travel #Work");
        for query in ["", "book", "FLIGHTS book", "#trav", "#work offsite", "work"] {
            assert!(matches(&task, query), "{query:?}");
        }
        for query in ["hotel", "#book", "book hotel"] {
            assert!(!matches(&task, query), "{query:?}");
        }
    }

    #[test]
    fn a_tag_is_the_same_in_any_case() {
        let task = item("- [ ] Book flights #travel #Work");
        assert!(has_tag(&task, "work"));
        assert!(has_tag(&task, "TRAVEL"));
        // The whole tag, not its start.
        assert!(!has_tag(&task, "trav"));
        assert!(!has_tag(&task, "home"));
    }

    #[test]
    fn tags_are_counted_once_a_task_and_listed_by_name() {
        let items = [
            item("- [ ] one #work #Eng"),
            item("- [ ] two #eng #design #eng"),
            item("- [ ] three #Work"),
            item("- [ ] four"),
        ];
        let counts = tag_counts(&items);
        let shown: Vec<(&str, usize)> = counts.iter().map(|(tag, count)| (tag.as_str(), *count)).collect();
        assert_eq!(shown, [("design", 1), ("Eng", 2), ("work", 2)]);
    }
}
