macro_rules! parallel_slot_obstacle {
    ($current_capacity:expr, $requested_capacity:expr, $same_owner:expr) => {
        if $current_capacity != $requested_capacity {
            ParallelSlotObstacle::CapacityMismatch
        } else if $same_owner {
            ParallelSlotObstacle::AlreadyOwned
        } else {
            ParallelSlotObstacle::None
        }
    };
}

pub(crate) use parallel_slot_obstacle;

macro_rules! may_release_parallel_slot {
    ($owner:expr, $requested_owner:expr, $lease:expr, $requested_lease:expr $(,)?) => {
        may_release_parallel_slot!($owner == $requested_owner, $lease == $requested_lease)
    };
    ($same_owner:expr, $same_lease:expr) => {
        $same_owner && $same_lease
    };
}

pub(crate) use may_release_parallel_slot;
