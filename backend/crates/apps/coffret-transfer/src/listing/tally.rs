use super::{Object, Role};
use std::collections::HashMap;

/// How many objects, and how many bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub objects: u64,
    pub bytes: u64,
}

impl Tally {
    pub fn add(&mut self, size: u64) {
        self.objects += 1;
        self.bytes += size;
    }

    /// The objects and bytes of `objects`, together.
    pub fn of<'a>(objects: impl IntoIterator<Item = &'a Object>) -> Self {
        let mut tally = Self::default();
        for object in objects {
            tally.add(object.size);
        }
        tally
    }
}

/// `objects` tallied by role, in the order of [`Role`].
pub fn by_role<'a>(objects: impl IntoIterator<Item = &'a Object>) -> Vec<(Role, Tally)> {
    let mut tallies: HashMap<Role, Tally> = HashMap::new();
    for object in objects {
        tallies.entry(object.role()).or_default().add(object.size);
    }
    let mut tallies: Vec<(Role, Tally)> = tallies.into_iter().collect();
    tallies.sort_by_key(|(role, _)| *role);
    tallies
}
