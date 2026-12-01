use super::Role;

/// One object in the bucket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object {
    pub key: String,
    pub size: u64,
    pub etag: String,
}

impl Object {
    /// What the object is to the Library, read off its key.
    pub fn role(&self) -> Role {
        Role::of(&self.key)
    }

    /// The object's name: the key past the last `/`, which is where the
    /// Library's prefix ends.
    pub fn name(&self) -> &str {
        self.key.rsplit('/').next().unwrap_or(&self.key)
    }
}
