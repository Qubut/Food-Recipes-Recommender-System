//! Who liked which dish, so a reason can name a count of people that really exists in the data.

use serde::{Deserialize, Serialize};

/// The people who liked each dish, by recipe number.
///
/// A person is a number in ascending order within a dish. It is not the number the portal gave
/// them, so the file this is stored in names nobody.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Likes(pub Vec<Vec<u32>>);

impl Likes {
    /// How many people liked both dishes.
    pub fn both(&self, first: u32, second: u32) -> usize {
        let people = |dish: u32| self.0.get(dish as usize).map_or(&[][..], Vec::as_slice);
        let (first, second) = (people(first), people(second));
        let (few, many) = match first.len() <= second.len() {
            true => (first, second),
            false => (second, first),
        };
        let shared = few
            .iter()
            .filter(|person| many.binary_search(person).is_ok());
        shared.count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_who_liked_both_dishes_are_counted_once() {
        let likes = Likes(vec![vec![1, 4, 9], vec![4], vec![0, 1, 2, 9]]);
        assert_eq!([likes.both(0, 2), likes.both(2, 0)], [2, 2]);
        assert_eq!([likes.both(1, 2), likes.both(0, 7)], [0, 0]);
    }
}
