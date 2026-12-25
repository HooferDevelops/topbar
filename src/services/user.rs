use crate::gfx::Image;

#[derive(Clone, Debug, Default)]
pub struct User {
    /// First name.
    pub name: String,
    pub avatar: Option<Image>,
}

pub fn start() {}

pub fn demo() -> User {
    User { name: "Alex".into(), avatar: None }
}
