// What the apps last heard of a view the core derives from what it keeps (who is who, the conflicts named): made
// again after each change, and told only as far as it differs. One place for that rule, so that no view tells twice.
pub(crate) struct Retold<T>(Option<T>);

impl<T> Default for Retold<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T: PartialEq> Retold<T> {
    // `made`, when it is not what the apps last heard.
    pub(crate) fn tell(&mut self, made: T) -> Option<&T> {
        if self.0.as_ref() == Some(&made) {
            return None;
        }
        Some(self.0.insert(made))
    }

    // What tells the apps how `made` differs from what they last heard, when it does: `differ` is given what they last
    // heard, None before the first time.
    pub(crate) fn tell_change<D>(&mut self, made: T, differ: impl FnOnce(Option<&T>, &T) -> D) -> Option<D> {
        if self.0.as_ref() == Some(&made) {
            return None;
        }
        let change = differ(self.0.as_ref(), &made);
        self.0 = Some(made);
        Some(change)
    }

    // What the apps were told of it otherwise than whole, a part of it made for the meantime: None before it was first
    // told, when there is nothing to amend.
    pub(crate) fn amend<D>(&mut self, told: impl FnOnce(&mut T) -> D) -> Option<D> {
        self.0.as_mut().map(told)
    }

    // Whether the apps heard it once: a view refreshed before it was first told would come before its place.
    pub(crate) fn was_told(&self) -> bool {
        self.0.is_some()
    }

    #[cfg(test)]
    pub(crate) fn heard(&self) -> Option<&T> {
        self.0.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_is_told_the_first_time_then_only_when_it_differs() {
        let mut retold = Retold::default();
        assert!(!retold.was_told());
        assert_eq!(retold.tell(1), Some(&1));
        assert_eq!(retold.tell(1), None);
        assert_eq!(retold.tell(2), Some(&2));
        assert!(retold.was_told());
    }

    #[test]
    fn a_change_is_made_from_what_the_apps_last_heard() {
        let mut retold = Retold::default();
        assert_eq!(retold.tell_change(3, |before, made| (before.copied(), *made)), Some((None, 3)));
        let mut asked = false;
        assert_eq!(retold.tell_change(3, |_, _| asked = true), None);
        assert!(!asked, "nothing differs: nothing is made");
        assert_eq!(retold.tell_change(5, |before, made| (before.copied(), *made)), Some((Some(3), 5)));
        assert_eq!(retold.heard(), Some(&5));
    }
}
