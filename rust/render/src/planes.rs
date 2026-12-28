use loom_runtime::display::{Scene, Step};
use loom_runtime::hashing::Map;
use loom_runtime::layout::tree::Kind;
use loom_runtime::model::Value;
use loom_runtime::session::{EvaluatedProperty, Session};
use loom_runtime::values::Values;
use std::ops::Range;

pub const CONTENT: usize = 0;
pub const BELOW: usize = 1;
pub const ABOVE: usize = 2;
pub const COUNT: usize = 3;

const BELOW_NATIVES: u16 = 237;
const ABOVE_NATIVES: u16 = 201;
const PAGER: u16 = 192;

pub fn splits(key: u16) -> bool {
    matches!(key, BELOW_NATIVES | ABOVE_NATIVES)
}

#[derive(Clone, Copy, Default, PartialEq, PartialOrd)]
enum Scrolls {
    #[default]
    No,
    Across,
    Down,
}

impl Scrolls {
    fn of(kind: u8, is_pager: bool) -> Self {
        match Kind::from_code(kind) {
            Some(Kind::HList) => Self::Across,
            Some(Kind::HScroll) if !is_pager => Self::Across,
            Some(Kind::Scroll | Kind::List | Kind::HScroll) => Self::Down,
            _ => Self::No,
        }
    }
}

fn shown(values: Values<'_>, props: &[EvaluatedProperty], key: u16) -> Option<Value> {
    let last = props.iter().rev().find(|p| p.action.is_none() && p.key == key)?;
    (values.truth(last.value) == Ok(true)).then_some(last.value)
}

fn leaves_scrolls(values: Values<'_>, value: Value) -> bool {
    let Value::Record(id) = value else { return false };
    values.record(id).is_ok_and(|(keys, fields)| {
        let named = |key: &_| values.string(*key) == Ok("inScroll");
        keys.iter().position(named).is_some_and(|at| values.truth(fields[at]) == Ok(true))
    })
}

#[derive(Default)]
pub struct Planes {
    routes: Vec<u64>,
    known: Map<u32, (usize, Scrolls)>,
    raises_in_scrolls: bool,
}

impl Planes {
    pub fn new(routes: Vec<u64>, raises_in_scrolls: bool) -> Self {
        Self { routes, raises_in_scrolls, ..Self::default() }
    }

    pub fn of(&mut self, session: &Session<'_>, instance: u32, path: &mut Vec<u32>) -> usize {
        let mut next = Some(instance);
        let (mut plane, mut scrolls) = (CONTENT, Scrolls::No);
        while let Some(index) = next.filter(|_| path.len() <= session.instances().len()) {
            if let Some(&known) = self.known.get(&index) {
                (plane, scrolls) = known;
                break;
            }
            let Some(item) = session.instances().get(index as usize) else { break };
            path.push(index);
            next = item.parent;
        }
        while let Some(index) = path.pop() {
            let item = &session.instances()[index as usize];
            let route = self.routes.iter().position(|&identity| identity == item.identity.0);
            if plane < COUNT
                && let Some(route) = route
            {
                plane = COUNT + 2 * route;
            }
            let hosted = plane >= COUNT && (plane - COUNT).is_multiple_of(2);
            if (plane == CONTENT || hosted)
                && let Some(props) = item.properties.slice(session.properties())
            {
                let shown = |key| shown(session.values(), props, key);
                let above = shown(ABOVE_NATIVES).is_some_and(|value| match scrolls {
                    Scrolls::No => true,
                    Scrolls::Across => leaves_scrolls(session.values(), value),
                    Scrolls::Down => false,
                });
                if hosted {
                    plane += usize::from(above);
                } else {
                    plane = if above { ABOVE } else { usize::from(shown(BELOW_NATIVES).is_some()) };
                }
                if !self.raises_in_scrolls {
                    let own = Scrolls::of(item.kind, shown(PAGER).is_some());
                    scrolls = if own > scrolls { own } else { scrolls };
                }
            }
            self.known.insert(index, (plane, scrolls));
        }
        plane
    }
}

#[derive(Default)]
pub struct Runs(Vec<(Range<usize>, usize)>);

impl Runs {
    pub fn read(&mut self, session: &Session<'_>, scene: &Scene) {
        self.0.clear();
        if !session.document().tree.properties.iter().any(|property| splits(property.key)) {
            return;
        }
        let (mut planes, mut path) = (Planes::default(), Vec::new());
        for (at, command) in scene.commands.iter().enumerate() {
            let plane = planes.of(session, command.instance, &mut path);
            match self.0.last_mut() {
                _ if plane == CONTENT => {}
                Some((run, last)) if run.end == at && *last == plane => run.end += 1,
                _ => self.0.push((at..at + 1, plane)),
            }
        }
    }

    pub fn has(&self, plane: usize) -> bool {
        self.0.iter().any(|run| run.1 == plane)
    }

    pub fn part(&self, hides: [bool; COUNT]) -> Option<Part<'_>> {
        let is_split = hides[CONTENT] || self.0.iter().any(|run| hides[run.1]);
        is_split.then_some(Part { runs: &self.0, hides })
    }
}

#[derive(Clone, Copy)]
pub struct Part<'a> {
    runs: &'a [(Range<usize>, usize)],
    hides: [bool; COUNT],
}

impl Part<'_> {
    pub fn hides(&self, plane: usize) -> bool {
        self.hides[plane]
    }

    pub fn cuts(&self, range: Range<usize>) -> bool {
        let next = self.runs.partition_point(|run| run.0.end <= range.start);
        self.runs.get(next).is_some_and(|run| run.0.start < range.end)
    }

    pub fn passes(&self, at: usize, step: Step) -> Option<usize> {
        let next = self.runs.partition_point(|run| run.0.end <= at);
        if let Some((run, plane)) = self.runs.get(next).filter(|run| run.0.start <= at) {
            return self.hides[*plane].then_some(run.end);
        }
        if !self.hides[CONTENT] {
            return None;
        }
        let end = if let Step::Group { end, .. } = step { (end as usize).max(at + 1) } else { at + 1 };
        let mut inside = self.runs[next..].iter().take_while(|run| run.0.start < end);
        inside.all(|run| self.hides[run.1]).then_some(end)
    }
}
