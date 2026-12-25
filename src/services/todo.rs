//! To-do list, stored in todo.json.
use crate::bus::{self, Chan};
use crate::config;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Todos {
    /// In the order the user gave them; finished ones keep their place until cleared.
    pub items: Vec<Todo>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Todo {
    pub id: u64,
    pub text: String,
    pub done: bool,
    #[serde(default)]
    pub due: Option<chrono::NaiveDate>,
}

impl Todos {
    pub fn left(&self) -> usize {
        self.items.iter().filter(|t| !t.done).count()
    }
    pub fn first(&self) -> Option<&Todo> {
        self.items.iter().find(|t| !t.done)
    }
    /// Adds an item at the top.
    pub fn add(&mut self, text: &str, due: Option<chrono::NaiveDate>) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let id = self.items.iter().map(|t| t.id).max().unwrap_or(0) + 1;
        self.items.insert(0, Todo { id, text: text.into(), done: false, due });
        self.save();
    }
    pub fn toggle(&mut self, id: u64) {
        self.edit(id, |t| t.done = !t.done);
    }
    pub fn edit(&mut self, id: u64, f: impl FnOnce(&mut Todo)) {
        if let Some(t) = self.items.iter_mut().find(|t| t.id == id) {
            f(t);
            self.save();
        }
    }
    pub fn remove(&mut self, id: u64) {
        self.items.retain(|t| t.id != id);
        self.save();
    }
    pub fn clear_done(&mut self) {
        self.items.retain(|t| !t.done);
        self.save();
    }
    /// Puts `id` right before `other`, or last. Call `save` once the drag ends.
    pub fn move_before(&mut self, id: u64, other: Option<u64>) {
        let Some(i) = self.items.iter().position(|t| t.id == id).filter(|_| other != Some(id)) else { return };
        let t = self.items.remove(i);
        let to = other.and_then(|o| self.items.iter().position(|t| t.id == o)).unwrap_or(self.items.len());
        self.items.insert(to, t);
    }
    pub fn save(&self) {
        CMD.send(self.items.clone());
    }
}

/// Saves the list.
static CMD: Chan<Vec<Todo>> = Chan::new();
const FILE: &str = "todo.json";

pub fn start() {
    super::spawn("todo", || {
        let rx = CMD.open();
        super::calendar::keep_broken::<Todos>(FILE);
        let old: Todos = config::load_json(FILE);
        if !old.items.is_empty() {
            bus::post(move |s| {
                let early = std::mem::replace(&mut s.todos, old);
                for t in early.items.into_iter().rev() {
                    s.todos.add(&t.text, t.due);
                }
            });
        }
        while let Ok(mut items) = rx.recv() {
            while let Ok(newer) = rx.try_recv() {
                items = newer;
            }
            config::save_json(FILE, &Todos { items });
        }
    });
}

pub fn demo() -> Todos {
    let t = |id, s: &str, done, due| Todo { id, text: s.into(), done, due: chrono::NaiveDate::from_ymd_opt(2026, 12, due) };
    Todos { items: vec![t(1, "Book the train to Uppsala", false, 3), t(2, "Send invoice", false, 0), t(3, "Water the plants", true, 0)] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing() {
        let mut l = demo();
        l.add("  ", None);
        l.add(" Buy milk ", None);
        assert_eq!((l.left(), l.items[0].text.as_str(), l.items[0].id), (3, "Buy milk", 4));
        l.toggle(4);
        assert_eq!(l.first().unwrap().id, 1);
        l.toggle(4);
        l.toggle(1);
        let order = |l: &Todos| l.items.iter().map(|t| t.id).collect::<Vec<_>>();
        l.move_before(4, Some(3));
        assert_eq!(order(&l), [1, 2, 4, 3]);
        l.move_before(4, Some(4));
        l.move_before(4, None);
        assert_eq!(order(&l), [1, 2, 3, 4]);
        l.move_before(9, Some(1));
        l.clear_done();
        assert_eq!(order(&l), [2, 4]);
        l.remove(2);
        assert_eq!(order(&l), [4]);
    }
}
