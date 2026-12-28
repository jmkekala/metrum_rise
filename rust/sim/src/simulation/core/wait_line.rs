// SPDX-License-Identifier: GPL-3.0-or-later

//! A line of those who wait to be served one after another, in the order they came. It knows
//! nothing of who stands in it or what they wait for: who serves it, and when, is its owner's.

use std::collections::VecDeque;

/// The distance between two neighbours of a line on the ground, metres: place `k` is `k` times it
/// from the head.
pub const PLACE_SPACING_M: f32 = 0.8;

/// Members in order of arrival, each with the slot it joined at. A member stands in it once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaitLine<T> {
    members: VecDeque<(T, u64)>,
}

// A derive would require the member type itself to have a default.
impl<T> Default for WaitLine<T> {
    fn default() -> Self {
        Self { members: VecDeque::new() }
    }
}

impl<T: Copy + PartialEq> WaitLine<T> {
    /// Puts `member` at the end at `slot`. O(1) amortised.
    pub(crate) fn join(&mut self, member: T, slot: u64) {
        debug_assert!(self.place(member).is_none(), "in the line already");
        debug_assert!(self.members.back().is_none_or(|&(_, joined)| joined <= slot));
        self.members.push_back((member, slot));
    }

    /// Who is served next and the slot it joined at. O(1).
    pub(crate) fn head(&self) -> Option<(T, u64)> {
        self.members.front().copied()
    }

    /// Takes the head out: everybody moves up one place. O(1).
    pub(crate) fn serve(&mut self) -> Option<T> {
        self.members.pop_front().map(|(member, _)| member)
    }

    /// The place of `member`, 0 at the head. O(place).
    pub fn place(&self, member: T) -> Option<usize> {
        self.members.iter().position(|&(other, _)| other == member)
    }

    /// Takes `member` out wherever it stands: those behind it move up. Returns whether it was
    /// there. O(line).
    pub(crate) fn leave(&mut self, member: T) -> bool {
        let place = self.place(member);
        place.is_some_and(|place| self.members.remove(place).is_some())
    }

    /// Keeps only the members `keep` accepts, in their order. O(line).
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(T) -> bool) {
        self.members.retain(|&(member, _)| keep(member));
    }

    /// Members and the slots they joined at, in order.
    pub fn iter(&self) -> impl Iterator<Item = (T, u64)> + '_ {
        self.members.iter().copied()
    }

    /// How many wait. O(1).
    #[allow(clippy::len_without_is_empty)] // a count for reports and tests; nothing asks whether it is zero
    pub fn len(&self) -> usize {
        self.members.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn members_are_served_in_order_and_move_up() {
        let mut line = WaitLine::default();
        for (member, slot) in [('a', 5), ('b', 5), ('c', 9), ('d', 12)] {
            line.join(member, slot);
        }
        assert_eq!((line.len(), line.head()), (4, Some(('a', 5))));
        assert_eq!(line.place('d'), Some(3));
        assert!(line.leave('b') && !line.leave('b'));
        assert_eq!((line.place('c'), line.place('d')), (Some(1), Some(2)));
        assert_eq!(line.serve(), Some('a'));
        line.join('b', 13);
        assert_eq!(line.iter().map(|(member, _)| member).collect::<String>(), "cdb");
        line.retain(|member| member != 'd');
        assert_eq!([line.serve(), line.serve(), line.serve()], [Some('c'), Some('b'), None]);
        assert_eq!((line.len(), line.head()), (0, None));
    }
}
