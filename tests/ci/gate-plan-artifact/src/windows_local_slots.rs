use std::num::NonZeroUsize;
use std::thread;

pub use super::windows_native_checks::WindowsRole;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScheduleError {
    InvalidSelection,
    WorkerPanicked,
}

pub fn plan(
    roles: &[WindowsRole],
    slots: NonZeroUsize,
) -> Result<Vec<Vec<WindowsRole>>, ScheduleError> {
    use WindowsRole::*;
    if !matches!(
        roles,
        [Boundaries]
            | [RepositoryLifecycle, RepositoryRemaining]
            | [Boundaries, RepositoryLifecycle, RepositoryRemaining]
    ) {
        return Err(ScheduleError::InvalidSelection);
    }
    let width = slots.get().min(roles.len());
    let mut shards = vec![Vec::new(); width];
    match width {
        1 => shards[0].extend_from_slice(roles),
        2 if roles.len() == 3 => {
            shards[0].push(Boundaries);
            shards[1].extend_from_slice(&[RepositoryLifecycle, RepositoryRemaining]);
        }
        _ => {
            for (shard, role) in shards.iter_mut().zip(roles) {
                shard.push(*role);
            }
        }
    }
    Ok(shards)
}

pub fn execute<T: Send>(
    roles: &[WindowsRole],
    slots: NonZeroUsize,
    run_role: impl Fn(usize, WindowsRole) -> T + Sync,
) -> Result<Vec<(WindowsRole, T)>, ScheduleError> {
    let shards = plan(roles, slots)?;
    thread::scope(|scope| {
        let workers = shards
            .into_iter()
            .enumerate()
            .map(|(index, roles)| {
                let run_role = &run_role;
                scope.spawn(move || {
                    roles
                        .into_iter()
                        .map(|role| (role, run_role(index, role)))
                        .collect::<Vec<_>>()
                })
            })
            .collect::<Vec<_>>();
        let mut observations = Vec::new();
        let mut lost_worker = false;
        for worker in workers {
            match worker.join() {
                Ok(completed) => observations.extend(completed),
                Err(_) => lost_worker = true,
            }
        }
        if lost_worker {
            Err(ScheduleError::WorkerPanicked)
        } else {
            Ok(observations)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::WindowsRole::*;
    use super::*;
    use std::sync::{Arc, Barrier};

    #[test]
    fn one_slot_drains_all_obligations_and_two_slots_have_two_real_shards() {
        let roles = [Boundaries, RepositoryLifecycle, RepositoryRemaining];
        let one = NonZeroUsize::new(1).unwrap();
        let two = NonZeroUsize::new(2).unwrap();
        assert_eq!(plan(&roles, one).unwrap(), vec![roles.to_vec()]);
        assert_eq!(
            plan(&roles, two).unwrap(),
            vec![
                vec![Boundaries],
                vec![RepositoryLifecycle, RepositoryRemaining]
            ]
        );
        let three = NonZeroUsize::new(3).unwrap();
        assert_eq!(
            plan(&roles, three).unwrap(),
            vec![
                vec![Boundaries],
                vec![RepositoryLifecycle],
                vec![RepositoryRemaining]
            ]
        );
    }

    #[test]
    fn two_shards_really_overlap_and_observe_each_role_even_if_one_is_red() {
        let roles = [Boundaries, RepositoryLifecycle, RepositoryRemaining];
        let barrier = Arc::new(Barrier::new(2));
        let observed = execute(&roles, NonZeroUsize::new(2).unwrap(), |shard, role| {
            if role != RepositoryRemaining {
                barrier.wait();
            }
            (shard, if role == RepositoryLifecycle { 15 } else { 0 })
        })
        .unwrap();
        assert_eq!(
            observed,
            [
                (Boundaries, (0, 0)),
                (RepositoryLifecycle, (1, 15)),
                (RepositoryRemaining, (1, 0))
            ]
        );
    }

    #[test]
    fn fewer_obligations_than_slots_does_not_create_empty_shards_and_invalid_maps_fail() {
        let slots = NonZeroUsize::new(7).unwrap();
        assert_eq!(plan(&[Boundaries], slots).unwrap(), [vec![Boundaries]]);
        for bad in [
            &[][..],
            &[RepositoryLifecycle][..],
            &[RepositoryRemaining, RepositoryLifecycle][..],
            &[Boundaries, Boundaries][..],
        ] {
            assert_eq!(plan(bad, slots), Err(ScheduleError::InvalidSelection));
        }
    }
}
