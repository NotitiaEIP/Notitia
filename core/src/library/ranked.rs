use std::ops::{Deref, DerefMut};
use std::sync::{Mutex, MutexGuard, PoisonError};

// The order the locks of the library are taken in, lowest first: a thread takes a lock only above every one it holds,
// so no two threads ever wait on each other. The tests check it at each lock, a release build does not: a lock taken
// out of order fails the tests instead of freezing a user's app one day.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Rank {
    // Held from reading "My devices" to telling them.
    Announcing,
    // Held from a change of the meetings to its file.
    Behind,
    // The conflicts are named under it, from the devices and the meetings.
    Notes,
    Organisation,
    People,
    Devices,
    Meetings,
    // Moved with the meetings they are read from.
    Stages,
    // Each of these is taken alone, or above the ones before, never with another of them.
    Settings,
    Identity,
    Invitation,
    Suggested,
    Receiving,
}

pub(crate) struct Ranked<T> {
    #[cfg(debug_assertions)]
    rank: Rank,
    mutex: Mutex<T>,
}

impl<T> Ranked<T> {
    pub(crate) fn new(rank: Rank, value: T) -> Self {
        #[cfg(not(debug_assertions))]
        let _ = rank;
        Self {
            #[cfg(debug_assertions)]
            rank,
            mutex: Mutex::new(value),
        }
    }
}

pub(crate) struct Held<'a, T> {
    guard: MutexGuard<'a, T>,
    #[cfg(debug_assertions)]
    rank: Rank,
}

impl<T> Deref for Held<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.guard
    }
}

impl<T> DerefMut for Held<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.guard
    }
}

#[cfg(debug_assertions)]
mod order {
    use std::cell::RefCell;

    use super::Rank;

    std::thread_local! {
        static HELD: RefCell<Vec<Rank>> = const { RefCell::new(Vec::new()) };
    }

    // Before waiting for the lock: a lock out of order is told even when no other thread holds it this time.
    pub(super) fn may_take(rank: Rank) {
        let highest = HELD.with(|held| held.borrow().iter().max().copied());
        if let Some(highest) = highest {
            assert!(highest < rank, "the lock {rank:?} is taken while {highest:?} is held");
        }
    }

    pub(super) fn took(rank: Rank) {
        HELD.with(|held| held.borrow_mut().push(rank));
    }

    // Guards may go in any order.
    pub(super) fn let_go(rank: Rank) {
        HELD.with(|held| {
            let mut held = held.borrow_mut();
            if let Some(at) = held.iter().rposition(|taken| *taken == rank) {
                held.remove(at);
            }
        });
    }
}

#[cfg(debug_assertions)]
impl<T> Drop for Held<'_, T> {
    fn drop(&mut self) {
        order::let_go(self.rank);
    }
}

// What `lock` takes: a lock of the library, ranked, or any other of the core.
pub(crate) trait Lock {
    type Held<'a>
    where
        Self: 'a;

    fn hold(&self) -> Self::Held<'_>;
}

impl<T> Lock for Mutex<T> {
    type Held<'a>
        = MutexGuard<'a, T>
    where
        T: 'a;

    fn hold(&self) -> MutexGuard<'_, T> {
        self.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<T> Lock for Ranked<T> {
    type Held<'a>
        = Held<'a, T>
    where
        T: 'a;

    fn hold(&self) -> Held<'_, T> {
        #[cfg(debug_assertions)]
        order::may_take(self.rank);
        let guard = self.mutex.hold();
        #[cfg(debug_assertions)]
        order::took(self.rank);
        Held {
            guard,
            #[cfg(debug_assertions)]
            rank: self.rank,
        }
    }
}

// A lock shared by its guards, as a claim on an audio received is.
impl<L: Lock> Lock for std::sync::Arc<L> {
    type Held<'a>
        = L::Held<'a>
    where
        L: 'a;

    fn hold(&self) -> L::Held<'_> {
        L::hold(self)
    }
}

// A listener of the app that panics must not lock the meetings away: nothing is left half changed under a lock.
pub(crate) fn lock<L: Lock>(lock: &L) -> L::Held<'_> {
    lock.hold()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locks_taken_in_their_order_are_held_together_and_in_any_order_let_go() {
        let (behind, notes, meetings) =
            (Ranked::new(Rank::Behind, 1), Ranked::new(Rank::Notes, 2), Ranked::new(Rank::Meetings, 3));
        let first = lock(&behind);
        let second = lock(&notes);
        let third = lock(&meetings);
        drop(second);
        assert_eq!(*first + *third, 4);
        drop(first);
        drop(third);
        // All let go: the lowest may be taken again.
        assert_eq!(*lock(&behind), 1);
    }

    #[test]
    #[cfg(debug_assertions)]
    fn a_lock_taken_below_one_held_fails_the_tests() {
        let (notes, meetings) = (Ranked::new(Rank::Notes, ()), Ranked::new(Rank::Meetings, ()));
        let taken = std::panic::catch_unwind(|| {
            let _meetings = lock(&meetings);
            let _notes = lock(&notes);
        });
        assert!(taken.is_err(), "notes under meetings");
        // The guard let go as the panic unwound: the thread holds nothing.
        let _notes = lock(&notes);
        let _meetings = lock(&meetings);
    }

    #[test]
    #[cfg(debug_assertions)]
    fn the_same_lock_twice_fails_the_tests_before_it_freezes() {
        let notes = Ranked::new(Rank::Notes, ());
        let taken = std::panic::catch_unwind(|| {
            let _first = lock(&notes);
            let _again = lock(&notes);
        });
        assert!(taken.is_err());
    }
}
