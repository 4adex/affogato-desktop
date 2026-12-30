//! The made-up pages and tasks the lookup and the model are tried on.
use affogato_gpui::context::{Entity, Kind, Life, Pointer, Span, lifecycle, parse_day};
use affogato_gpui::store::Item;
use chrono::DateTime;

pub const ROLES: [&str; 4] = ["Student", "Developer", "Club", "Home"];
pub const NOW: &str = "2026-09-27T11:00:00+05:30";

pub fn world() -> (Vec<Entity>, Vec<Item>) {
    let now = DateTime::parse_from_rfc3339(NOW).unwrap();
    let mut all: Vec<Entity> = vec![];
    let mut items = vec![];
    for line in include_str!("pages.txt").lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let task = |title: &str, status: &str, page: &str| Item {
            title: title.into(),
            status: status.into(),
            entities: vec![page.into()],
            ..Item::default()
        };
        if let Some(text) = line.strip_prefix("- ") {
            let e = all.last_mut().unwrap();
            e.pointers.push(Pointer {
                id: format!("{}/{}", e.id, e.pointers.len()),
                text: text.into(),
                ..Default::default()
            });
        } else if let Some(title) = line.strip_prefix("* ") {
            items.push(task(title, "open", &all.last().unwrap().id));
        } else if let Some(title) = line.strip_prefix("x ") {
            items.push(task(title, "done", &all.last().unwrap().id));
        } else {
            let part: Vec<_> = line.split('|').map(str::trim).collect();
            let start = parse_day(part[3]);
            let archived = part.get(5) == Some(&"archived");
            all.push(Entity {
                id: part[1].into(),
                kind: Kind::from_name(part[0]),
                title: part[1].into(),
                roles: vec![ROLES.iter().position(|r| *r == part[2]).unwrap() as i64 + 1],
                span: start.map(|start| Span {
                    end: parse_day(part[4]),
                    ..Span::day(start)
                }),
                key_dates: vec![],
                pointers: vec![],
                summary: None,
                archived,
                keep: false,
                touched: now.timestamp(),
                open_tasks: 0,
                life: Life::Active,
            });
        }
    }
    let ids: Vec<String> = all.iter().map(|e| e.id.clone()).collect();
    for e in &mut all {
        for p in &mut e.pointers {
            let text = p.text.clone();
            for name in affogato_gpui::context::link_names(&text) {
                let page = ids.iter().find(|id| *id == name);
                let page = page.unwrap_or_else(|| panic!("no page {name}"));
                p.links.insert(name.to_lowercase(), page.clone());
            }
        }
        e.life = lifecycle(e, &now);
    }
    (all, items)
}
