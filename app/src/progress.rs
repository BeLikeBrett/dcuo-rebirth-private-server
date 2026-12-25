//! The Progress screen: what we're building right now, what we need recorded, then every part of the game and how far it is.
//! Read from docs/CHECKLIST.md, which people also see on GitHub.
use crate::style::{self, *};
use eframe::egui::{self, pos2, vec2, Align2, Color32, CursorIcon, Painter, Pos2, Rect, ScrollArea, Sense, Stroke, Ui, UiBuilder};
use std::collections::HashSet;

#[cfg(test)]
const CHECKLIST: &str = include_str!("../../docs/CHECKLIST.md");
/// The parts of the game after the goals, with their pictures. The story has a list for each mentor.
const AREAS: [(&str, Icon); 8] = [("Story", Icon::Story), ("Powers", Icon::Powers), ("Combat", Icon::Combat), ("Your character", Icon::Hero), ("World", Icon::World),
    ("Group play", Icon::Group), ("Episodes", Icon::Episodes), ("Server and app", Icon::Servers)];
const MENTORS: [(&str, bool); 6] = [("Superman", true), ("Batman", true), ("Wonder Woman", true), ("Lex Luthor", false), ("The Joker", false), ("Circe", false)];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Works,
    /// Some of it is there.
    Building,
    /// Nobody has recorded it in the official game yet.
    Recording,
    Todo,
}

impl State {
    fn name(self) -> &'static str {
        match self {
            Self::Works => "Works",
            Self::Building => "Being built",
            Self::Recording => "Needs a recording",
            Self::Todo => "Not started",
        }
    }

    fn color(self) -> Color32 {
        match self {
            Self::Works => GREEN,
            Self::Building => GOLD,
            Self::Recording | Self::Todo => DIM,
        }
    }
}

pub struct Thing {
    pub name: String,
    pub note: String,
    pub state: State,
    /// Which side it is for, where that matters: true for heroes.
    side: Option<bool>,
}

/// A few things that belong together: a goal, a chapter of the story, a power.
pub struct Chapter {
    levels: Option<[u32; 2]>,
    pub title: String,
    pub note: String,
    /// Only this mentor gives it.
    own: bool,
    pub things: Vec<Thing>,
}

struct Area {
    name: &'static str,
    icon: Icon,
    about: String,
    chapters: Vec<Chapter>,
}

/// The pages before the parts of the game.
const NOW: usize = 0;
const WANTED: usize = 1;
const FIRST: usize = 2;

/// How many work, how many are being built, and how many there are.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Count {
    pub works: usize,
    pub building: usize,
    pub all: usize,
}

pub struct Progress {
    goals: Vec<Chapter>,
    /// What we'd like somebody to record, most wanted first.
    pub wanted: Vec<Chapter>,
    areas: Vec<Area>,
    /// The story of each mentor, from level 1 to 30.
    routes: Vec<Vec<Chapter>>,
    whole: Count,
    /// NOW, WANTED, then the areas.
    at: usize,
    mentor: usize,
    /// Chapters that are open: area, mentor, chapter.
    open: HashSet<(usize, usize, usize)>,
}

/// The lines under a heading, up to the next one.
fn section<'a>(list: &'a str, heading: &'a str) -> impl Iterator<Item = &'a str> {
    list.lines().skip_while(move |l| !(l.starts_with('#') && l.contains(heading))).skip(1).take_while(|l| !l.starts_with('#')).map(str::trim)
}

/// `- [ ] 🟡 Name · a word about it`. Without a mark it is `otherwise`.
fn thing(line: &str, otherwise: State) -> Option<Thing> {
    let (tick, rest) = line.strip_prefix("- [")?.split_once("] ")?;
    let (state, rest) = match (tick, rest.split_once(' ')) {
        ("x", _) => (State::Works, rest),
        (_, Some(("\u{1f7e1}", rest))) => (State::Building, rest),
        (_, Some(("\u{1f3a5}", rest))) => (State::Recording, rest),
        _ => (otherwise, rest),
    };
    let (name, note) = rest.split_once(" \u{b7} ").unwrap_or((rest, ""));
    Some(Thing { name: name.replace('*', ""), note: note.into(), state, side: None })
}

/// "**Level 6 to 8 · Gotham's Gang War**" or "**Fire**", then a line about it, then its boxes.
fn chapters<'a>(lines: impl Iterator<Item = &'a str>, otherwise: State, own: bool) -> Vec<Chapter> {
    let mut out: Vec<Chapter> = Vec::new();
    let mut side = None;
    for line in lines {
        if let Some(head) = line.strip_prefix("**").and_then(|l| l.strip_suffix("**")) {
            let split = head.split_once(" \u{b7} ").and_then(|(levels, title)| Some((levels.split_once("evel ")?.1, title)));
            let levels = split.map(|(levels, _)| {
                let mut numbers = levels.split(" to ").filter_map(|n| n.trim().parse().ok());
                let from = numbers.next().unwrap_or(1);
                [from, numbers.next().unwrap_or(from)]
            });
            side = None;
            out.push(Chapter { levels, title: split.map_or(head, |s| s.1).into(), note: String::new(), own, things: Vec::new() });
        } else if line == "Heroes:" || line == "Villains:" {
            side = Some(line == "Heroes:");
        } else if let Some(now) = out.last_mut() {
            match thing(line, otherwise) {
                Some(t) => now.things.push(Thing { side, ..t }),
                None if now.things.is_empty() && now.note.is_empty() => now.note = line.into(),
                None => {}
            }
        }
    }
    out
}

fn count<'a>(chapters: impl IntoIterator<Item = &'a Chapter>) -> Count {
    chapters.into_iter().flat_map(|c| &c.things).fold(Count::default(), |n, t| Count {
        works: n.works + (t.state == State::Works) as usize, building: n.building + (t.state == State::Building) as usize, all: n.all + 1,
    })
}

/// How much works (green) and is being built (gold), out of everything.
pub fn meter(paint: &Painter, rect: Rect, count: Count) {
    let all = count.all.max(1) as f32;
    let (works, started) = (count.works as f32 / all, (count.works + count.building) as f32 / all);
    // At least a block of each, however little it is.
    let one = 0.9 * rect.height().max(6.0) / rect.width();
    let green = if count.works > 0 { works.max(one) } else { 0.0 };
    let gold = if count.building > 0 { started.max(green + one) } else { green };
    style::blocks(paint, rect, |t| if t < green { Some(GREEN) } else if t < gold { Some(GOLD) } else { None });
}

/// The sign for a state: a tick, a half full circle, or an empty one.
pub fn sign(paint: &Painter, at: Pos2, state: State) {
    match state {
        State::Works => style::icon(paint, at, Icon::Tick, 19.0, GREEN),
        State::Building => style::icon(paint, at, Icon::Half, 19.0, GOLD),
        State::Recording | State::Todo => {
            paint.circle_stroke(at, 6.2, Stroke::new(1.8, DIM));
        }
    }
}

impl Progress {
    /// The same page with another list, if this launcher can make sense of it.
    pub fn renew(&mut self, list: &str) {
        let new = Self::read(list);
        let whole = !new.goals.is_empty() && !new.wanted.is_empty() && new.areas.iter().skip(1).all(|a| !a.chapters.is_empty()) && new.routes.iter().all(|r| !r.is_empty());
        if whole {
            *self = Self { at: self.at, mentor: self.mentor, open: std::mem::take(&mut self.open), ..new };
        }
    }

    pub fn read(list: &str) -> Self {
        let first = |hero: bool| section(list, "Pick a mentor").filter_map(|l| thing(l, State::Recording)).find(|t| t.name.ends_with(if hero { "hero side" } else { "villain side" }));
        let routes: Vec<Vec<Chapter>> = MENTORS.map(|(name, hero)| {
            let start = first(hero).map(|t| Chapter { levels: Some([1, 4]), title: "The Awakening".into(), note: "Your way off Brainiac's ship".into(), own: false, things: vec![Thing { name: "Brainiac's ship".into(), ..t }] });
            let (own, shared) = (format!("{name} ("), if hero { "Story: every hero" } else { "Story: every villain" });
            let mut all: Vec<Chapter> = start.into_iter().chain(chapters(section(list, &own), State::Recording, true)).chain(chapters(section(list, shared), State::Recording, false)).collect();
            all.sort_by_key(|c| c.levels);
            all
        }).into();
        let areas: Vec<Area> = AREAS.map(|(name, icon)| {
            let heading = format!("## {name}");
            let lines = || list.lines().skip_while(|l| *l != heading).skip(1).take_while(|l| !l.starts_with('#')).map(str::trim);
            Area { name, icon, about: lines().find(|l| !l.is_empty()).unwrap_or_default().into(), chapters: chapters(lines(), State::Todo, false) }
        }).into();
        // Every line of the list once. A mission two mentors share is one mission, and the goals only repeat what comes after them.
        let parts = list.split_once("\n## Story\n").map_or(list, |(_, rest)| rest);
        let whole = parts.lines().filter_map(|l| thing(l.trim(), State::Recording)).fold(Count::default(), |n, t| Count {
            works: n.works + (t.state == State::Works) as usize, building: n.building + (t.state == State::Building) as usize, all: n.all + 1,
        });
        Self { goals: chapters(section(list, "Right now"), State::Todo, false), wanted: chapters(section(list, "Wanted"), State::Recording, false), areas, routes, whole, at: NOW, mentor: 0, open: HashSet::new() }
    }

    /// What we're working on first, for the first page.
    pub fn first_goal(&self) -> Option<(&Chapter, Count)> {
        self.goals.first().map(|g| (g, count([g])))
    }

    /// Closes every list, for whoever comes to the page anew.
    pub fn close_lists(&mut self) {
        self.open.clear();
    }

    /// Opens the page with what we need recorded.
    pub fn show_wanted(&mut self) {
        self.at = WANTED;
    }

    fn of_area(&self, at: usize) -> Count {
        if at == 0 { self.stories() } else { count(&self.areas[at].chapters) }
    }

    /// All six ways through the story, the chapters they share only once.
    fn stories(&self) -> Count {
        let own = self.routes.iter().flatten().filter(|c| c.own);
        let shared = [0, 3].into_iter().flat_map(|r| self.routes[r].iter().filter(|c| !c.own));
        count(own.chain(shared))
    }

    /// True when the player wants to record something.
    pub fn show(&mut self, ui: &mut Ui, paints: &Paints, [names, right]: [Rect; 2]) -> bool {
        let mut record = false;
        ui.scope_builder(UiBuilder::new().max_rect(names), |ui| {
            ScrollArea::vertical().id_salt("areas").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                for (at, name, about, icon) in [(NOW, "Right now", "What we're building", Icon::Goal), (WANTED, "Wanted", "What we need recorded", Icon::Record)] {
                    if style::entry(ui, paints, name, about, Mark::Icon(icon), self.at == at).clicked() {
                        self.at = at;
                    }
                }
                ui.add_space(7.0);
                for (i, area) in self.areas.iter().enumerate() {
                    let n = self.of_area(i);
                    if style::entry(ui, paints, area.name, &format!("{} of {} {}", n.works, n.all, if n.works == 1 { "works" } else { "work" }), Mark::Icon(area.icon), self.at == FIRST + i).clicked() {
                        self.at = FIRST + i;
                    }
                }
            });
        });
        ui.scope_builder(UiBuilder::new().max_rect(right), |ui| {
            match self.at {
                NOW => self.now(ui, paints),
                WANTED => record = self.asks(ui, paints),
                _ => self.area(ui, paints),
            }
        });
        record
    }

    /// A headline with how far it is: the numbers say what the colors mean.
    fn top(ui: &mut Ui, name: &str, about: &str, n: Count, missing: &str) {
        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 31.0), Sense::hover());
        style::short(ui.painter(), line.left_center(), name, title(23.0), WHITE, line.width());
        ui.label(egui::RichText::new(about).size(15.0).color(SOFT));
        ui.add_space(5.0);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width() - 5.0, 17.0), Sense::hover());
        meter(ui.painter(), rect.translate(vec2(2.5, 0.0)).shrink2(vec2(0.0, 1.5)), n);
        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 27.0), Sense::hover());
        let mut x = line.left() + 1.0;
        for (state, words) in [(State::Works, format!("{} work", n.works)), (State::Building, format!("{} being built", n.building)), (State::Recording, format!("{} {missing}", n.all - n.works - n.building))] {
            sign(ui.painter(), pos2(x + 7.0, line.center().y), state);
            x = style::write(ui.painter(), pos2(x + 21.0, line.center().y), Align2::LEFT_CENTER, &words, text(14.5), WHITE).right() + 18.0;
        }
        ui.add_space(4.0);
    }

    fn now(&self, ui: &mut Ui, paints: &Paints) {
        Self::top(ui, "How far the whole game is", "Missions, powers, places, gear and everything else, counted together.", self.whole, "to go");
        style::heading(ui, "What we're building right now");
        ui.add_space(4.0);
        cards(ui, paints, "goals", &self.goals);
    }

    /// True when the player wants to record something.
    fn asks(&self, ui: &mut Ui, paints: &Paints) -> bool {
        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
        style::short(ui.painter(), line.left_center(), "Wanted", title(23.0), WHITE, line.width() - 130.0);
        let place = Rect::from_min_max(pos2(line.right() - 126.0, line.top()), pos2(line.right() - 6.0, line.bottom()));
        let record = style::button(&mut ui.new_child(UiBuilder::new().max_rect(place).id_salt("record")), paints, "Record", Kind::Main, true).clicked();
        ui.label(egui::RichText::new("We can't build these until somebody records them in the official game. Most needed first. Pick one, hit Record and play it.").size(15.0).color(SOFT));
        ui.add_space(8.0);
        cards(ui, paints, "wanted", &self.wanted);
        record
    }

    fn area(&mut self, ui: &mut Ui, paints: &Paints) {
        let at = self.at - FIRST;
        let story = at == 0;
        if story {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (i, (name, hero)) in MENTORS.into_iter().enumerate() {
                    if i == 3 {
                        ui.add_space(6.0);
                    }
                    if style::pick(ui, paints, name, self.mentor == i, if hero { HERO } else { VILLAIN }) {
                        self.mentor = i;
                    }
                }
            });
            ui.add_space(4.0);
        }
        let (name, _) = MENTORS[self.mentor];
        let shown = if story { &self.routes[self.mentor] } else { &self.areas[at].chapters };
        let n = count(shown);
        if story {
            Self::top(ui, &format!("{name}'s story"), "Every mission from level 1 to 30 with this mentor.", n, "need a recording");
        } else {
            let missing = if shown.iter().flat_map(|c| &c.things).any(|t| t.state == State::Recording) { "to go, most need a recording" } else { "not started" };
            Self::top(ui, self.areas[at].name, &self.areas[at].about, n, missing);
        }
        let mut turned = None;
        ScrollArea::vertical().id_salt((self.at, self.mentor)).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            for (i, c) in shown.iter().enumerate() {
                let key = (self.at, if story { self.mentor } else { 0 }, i);
                let open = self.open.contains(&key);
                if row(ui, paints, c, open, story.then_some(MENTORS[self.mentor])) {
                    turned = Some(key);
                }
                if open {
                    for t in &c.things {
                        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width() - 6.0, 27.0), Sense::hover());
                        if ui.is_rect_visible(rect) {
                            let left = rect.left() + if story { 112.0 } else { 32.0 };
                            let end = style::write(ui.painter(), pos2(rect.right() - 12.0, rect.center().y), Align2::RIGHT_CENTER, t.state.name(), text(14.0), t.state.color());
                            line(ui.painter(), pos2(left, rect.center().y), end.left() - left - 14.0, t);
                        }
                    }
                    ui.add_space(8.0);
                }
            }
        });
        if let Some(key) = turned {
            if !self.open.remove(&key) {
                self.open.insert(key);
            }
        }
    }
}

/// A numbered card for each goal, with everything that belongs to it.
fn cards(ui: &mut Ui, paints: &Paints, name: &str, goals: &[Chapter]) {
    ScrollArea::vertical().id_salt(name).auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        let wide = ui.available_width() - 6.0;
        let columns = if wide > 600.0 { 2 } else { 1 };
        for (i, goal) in goals.iter().enumerate() {
            // Heroes at the left and villains at the right, or everything spread over both columns.
            let of = |side: bool| goal.things.iter().filter(|t| t.side == Some(side)).collect::<Vec<_>>();
            let (heroes, villains) = (of(true), of(false));
            let sides = !heroes.is_empty() && !villains.is_empty();
            let lists: Vec<Vec<&Thing>> = if sides { vec![heroes, villains] } else {
                goal.things.iter().collect::<Vec<_>>().chunks(goal.things.len().div_ceil(columns).max(1)).map(<[_]>::to_vec).collect()
            };
            let head = if sides { 25.0 } else { 0.0 };
            let high = |l: &Vec<&Thing>| head + 25.0 * l.len() as f32;
            let note = ui.painter().layout(goal.note.clone(), text(14.0), SOFT, wide - 74.0);
            let top = 56.0 + note.size().y;
            let lines = if columns == 2 { lists.iter().map(high).fold(0.0, f32::max) } else { lists.iter().map(high).sum::<f32>() + if sides { 6.0 } else { 0.0 } };
            let (rect, _) = ui.allocate_exact_size(vec2(wide, top - 1.0 + lines), Sense::hover());
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let paint = ui.painter();
            style::card(paint, paints, rect);
            style::write(paint, pos2(rect.left() + 27.0, rect.top() + 29.0), Align2::CENTER_CENTER, &format!("{}", i + 1), title(27.0), CYAN);
            let left = rect.left() + 54.0;
            let mut end = rect.right() - 14.0;
            // How far it is, unless all of it waits for somebody to record it.
            if goal.things.iter().any(|t| t.state != State::Recording) {
                let n = count([goal]);
                meter(paint, Rect::from_min_size(pos2(end - 100.0, rect.top() + 21.0), vec2(98.0, 10.0)), n);
                end = style::write(paint, pos2(end - 110.0, rect.top() + 27.0), Align2::RIGHT_CENTER, &format!("{} of {}", n.works, n.all), title(14.0), WHITE).left() - 6.0;
            }
            style::short(paint, pos2(left, rect.top() + 21.0), &goal.title, strong(16.5), WHITE, end - left);
            paint.galley(pos2(left, rect.top() + 33.0), note, SOFT);
            let column = (rect.right() - 12.0 - left) / columns as f32;
            let mut at = pos2(left, rect.top() + top);
            for (k, list) in lists.iter().enumerate() {
                if sides {
                    let (name, color) = if k == 0 { ("Heroes", HERO) } else { ("Villains", VILLAIN) };
                    style::write(paint, at, Align2::LEFT_CENTER, name, title(14.0), mix(color, WHITE, 0.25));
                }
                for (n, t) in list.iter().enumerate() {
                    line(paint, at + vec2(0.0, head + 25.0 * n as f32), column - 14.0, t);
                }
                at += if columns == 2 { vec2(column, 0.0) } else { vec2(0.0, high(list) + 6.0) };
            }
        }
        ui.add_space(4.0);
    });
}

/// One thing: its sign, its name, and what there is to say about it as far as that fits.
fn line(paint: &Painter, at: Pos2, wide: f32, t: &Thing) {
    sign(paint, at + vec2(8.0, 0.0), t.state);
    let left = at + vec2(26.0, 0.0);
    let name = paint.layout_no_wrap(t.name.clone(), text(15.0), WHITE).size().x.min(wide - 26.0);
    style::short(paint, left, &t.name, text(15.0), if t.state == State::Works { WHITE } else { mix(SOFT, WHITE, 0.6) }, wide - 26.0);
    if !t.note.is_empty() && wide - 26.0 - name > 60.0 {
        style::short(paint, left + vec2(name + 9.0, 0.5), &t.note, text(14.0), SOFT, wide - 35.0 - name);
    }
}

/// The head of a chapter. True when it is clicked.
fn row(ui: &mut Ui, paints: &Paints, c: &Chapter, open: bool, mentor: Option<(&str, bool)>) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width() - 6.0, 49.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, &c.title));
    if ui.is_rect_visible(rect) {
        let warm = style::lit(ui, &r);
        let paint = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        paint.add(paints.plate(&cut(rect.shrink(0.8), 6.0), mix(Color32::from_rgb(27, 41, 60), BLUE, warm * 0.35), Stroke::new(1.4, mix(Color32::from_rgb(48, 68, 92), CYAN, warm * 0.6))));
        let y = rect.center().y;
        style::chevron(&paint, pos2(rect.left() + 16.0, y), ui.ctx().animate_bool_with_time(r.id.with("open"), open, 0.14), mix(SOFT, CYAN, warm));
        let mut x = rect.left() + 32.0;
        if let Some([from, to]) = c.levels {
            let text = if from == to { format!("Level {from}") } else { format!("Level {from}-{to}") };
            style::write(&paint, pos2(x, y), Align2::LEFT_CENTER, &text, title(13.5), CYAN);
            x += 82.0;
        }
        let n = count([c]);
        let bar = Rect::from_center_size(pos2(rect.right() - 14.0 - 45.0, y), vec2(90.0, 10.0));
        meter(&paint, bar, n);
        let end = style::write(&paint, pos2(bar.left() - 10.0, y), Align2::RIGHT_CENTER, &format!("{} of {}", n.works, n.all), title(14.0), if n.works > 0 { WHITE } else { DIM });
        let mut width = end.left() - x - 12.0;
        if let Some((name, hero)) = mentor.filter(|_| c.own && width > 260.0) {
            let tag = style::write(&paint, pos2(end.left() - 14.0, y), Align2::RIGHT_CENTER, &format!("{name} only"), text(13.5), if hero { HERO } else { VILLAIN });
            width = tag.left() - x - 10.0;
        }
        style::short(&paint, pos2(x, rect.top() + 17.0), &c.title, strong(15.5), WHITE, width);
        style::short(&paint, pos2(x, rect.top() + 35.0), &c.note, text(14.0), SOFT, width);
    }
    r.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_chapters_and_states() {
        let list = "## Right now\n\nGoals.\n\n**Get to Grodd**  \nIn one go\n\n- [x] A\n- [ ] \u{1f7e1} B \u{b7} half\n- [ ] C\n\n## Story\n\n### Superman (Meta hero)\n\n**Level 5 \u{b7} Survival**  \nGrodd in town\n\n- [ ] \u{1f3a5} D\n**About level 6 to 8 \u{b7} More**\nBane\n- [ ] E\n";
        let goals = chapters(section(list, "Right now"), State::Todo, false);
        assert_eq!((goals.len(), goals[0].title.as_str(), goals[0].note.as_str(), goals[0].levels), (1, "Get to Grodd", "In one go", None));
        assert_eq!(goals[0].things.iter().map(|t| (t.name.as_str(), t.note.as_str(), t.state)).collect::<Vec<_>>(), [("A", "", State::Works), ("B", "half", State::Building), ("C", "", State::Todo)]);
        assert_eq!(count(&goals), Count { works: 1, building: 1, all: 3 });
        let story = chapters(section(list, "Superman ("), State::Recording, true);
        assert_eq!(story.iter().map(|c| (c.levels, c.title.as_str(), c.things[0].state)).collect::<Vec<_>>(), [(Some([5, 5]), "Survival", State::Recording), (Some([6, 8]), "More", State::Recording)]);
    }

    /// Nothing on the list is lost on the way here, and the numbers add up.
    #[test]
    fn everything_is_shown_once() {
        let p = Progress::read(CHECKLIST);
        for (r, (name, hero)) in p.routes.iter().zip(MENTORS) {
            assert_eq!((r[0].levels.unwrap()[0], r.iter().filter_map(|c| c.levels).map(|l| l[1]).max()), (1, Some(30)), "{name}");
            assert!(r.iter().all(|c| !c.note.is_empty() && !c.things.is_empty()), "{name}");
            assert!(r.iter().any(|c| c.own) && r.iter().any(|c| !c.own), "{name} {hero}");
        }
        assert!(p.goals.len() >= 3 && p.wanted.len() >= 3);
        // What we're building needs nothing, and what we want can't be built without it.
        assert!(p.goals.iter().flat_map(|g| &g.things).all(|t| t.state != State::Recording));
        assert!(p.wanted.iter().flat_map(|g| &g.things).all(|t| t.state == State::Recording));
        assert!(p.goals.iter().chain(&p.wanted).chain(p.areas.iter().skip(1).flat_map(|a| &a.chapters)).all(|c| !c.note.is_empty() && !c.things.is_empty()));
        assert!(p.areas.iter().all(|a| !a.about.is_empty()) && p.areas.iter().skip(1).all(|a| !a.chapters.is_empty()));
        let sum = (0..AREAS.len()).map(|i| p.of_area(i)).fold(Count::default(), |a, b| Count { works: a.works + b.works, building: a.building + b.building, all: a.all + b.all });
        assert_eq!(sum, p.whole);
        let boxes = CHECKLIST.lines().filter(|l| l.starts_with("- [")).count();
        let above = CHECKLIST.split("\n## Story\n").next().unwrap().lines().filter(|l| l.starts_with("- [")).count();
        assert_eq!(p.whole.all, boxes - above);
    }
}
