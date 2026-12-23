//! Keeps track of an uninstaller and every process it starts.
//!
//! Many uninstallers copy themselves to a temp folder, start the copy and exit
//! at once. Waiting for the first process alone would end far too early.

/// Adds newly started children of `family` to it, and says whether any
/// descendant (not the first process) is still running.
///
/// `family[0]` is the process that was launched. `processes` is (id, parent id)
/// for everything running now.
pub fn descendants(family: &mut Vec<u32>, processes: &[(u32, u32)]) -> bool {
    // A child may have started children of its own since the last look.
    loop {
        let new: Vec<u32> = processes
            .iter()
            .filter(|(id, parent)| family.contains(parent) && !family.contains(id))
            .map(|(id, _)| *id)
            .collect();
        if new.is_empty() {
            break;
        }
        family.extend(new);
    }
    let first = family[0];
    processes.iter().any(|(id, _)| *id != first && family.contains(id))
}

#[cfg(test)]
mod tests {
    use super::descendants;

    #[test]
    fn follows_an_uninstaller_that_hands_over_to_a_copy() {
        let mut family = vec![100];
        // The uninstaller (100) has started a temp copy (200); an unrelated process (7) runs too.
        assert!(descendants(&mut family, &[(100, 1), (200, 100), (7, 1)]));
        // The first process exits; the copy starts a helper (300).
        assert!(descendants(&mut family, &[(200, 100), (300, 200), (7, 1)]));
        assert_eq!(family, [100, 200, 300]);
        // The copy exits, the helper is still working.
        assert!(descendants(&mut family, &[(300, 200), (7, 1)]));
        // Everything it started is gone: done, whatever else is running.
        assert!(!descendants(&mut family, &[(7, 1), (8, 7)]));
    }

    #[test]
    fn an_uninstaller_with_no_children_is_done_when_it_exits() {
        let mut family = vec![100];
        assert!(!descendants(&mut family, &[(100, 1), (7, 1)]));
        assert!(!descendants(&mut family, &[(7, 1)]));
    }

    #[test]
    fn a_child_that_outlives_a_short_lived_parent_is_still_found() {
        // The parent exited between two looks, but the child still names it as parent.
        let mut family = vec![100];
        assert!(descendants(&mut family, &[(200, 100)]));
    }
}
