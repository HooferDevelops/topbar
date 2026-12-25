use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Todos {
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
    pub fn add(&mut self, text: &str, due: Option<chrono::NaiveDate>) {
        let id = self.items.iter().map(|t| t.id).max().unwrap_or(0) + 1;
        self.items.push(Todo { id, text: text.trim().into(), done: false, due });
        self.save();
    }
    pub fn save(&self) {}
}

pub fn start() {}

pub fn demo() -> Todos {
    let t = |id, s: &str, done| Todo { id, text: s.into(), done, due: None };
    Todos { items: vec![t(1, "Book the train to Uppsala", false), t(2, "Send invoice", false), t(3, "Water the plants", true)] }
}
