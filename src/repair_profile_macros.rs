#[macro_export]
#[doc(hidden)]
macro_rules! repair_count {
    (swap_star_calls) => {
        $crate::repair_count!(@index move_calls, 4);
    };
    ($field:ident[$movement:expr]) => {
        $crate::repair_count!(@index $field, $crate::repair_profile::move_kind($movement));
    };
    (@index $field:ident, $index:expr) => {
        #[cfg(feature = "repair-profile")]
        $crate::repair_profile::count(|counters| counters.$field[$index] += 1);
    };
    ($field:ident) => {
        $crate::repair_count!($field, 1);
    };
    ($field:ident, $by:expr) => {
        #[cfg(feature = "repair-profile")]
        $crate::repair_profile::count(|counters| counters.$field += $by as u64);
    };
}
