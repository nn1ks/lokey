use crate::Key;
use crate::action::{HoldTap, Layer, NoOp, Ordered, PerLayer, Sticky, Toggle, Unordered};
use crate::odyn::ActionEntryId;
use crate::odyn::allocator::AllocatedAction;
use generic_array::{ArrayLength, GenericArray};
use seq_macro::seq;

/// Trait for actions to report whether they contain a given action entry ID.
pub trait ContainsEntry {
    /// Returns `true` if this action or any of its children has the given action entry ID.
    fn contains_entry(&self, entry_id: ActionEntryId) -> bool;
}

impl ContainsEntry for NoOp {
    fn contains_entry(&self, _entry_id: ActionEntryId) -> bool {
        false
    }
}

impl ContainsEntry for Key {
    fn contains_entry(&self, _entry_id: ActionEntryId) -> bool {
        false
    }
}

impl ContainsEntry for Layer {
    fn contains_entry(&self, _entry_id: ActionEntryId) -> bool {
        false
    }
}

impl ContainsEntry for AllocatedAction<'static> {
    fn contains_entry(&self, entry_id: ActionEntryId) -> bool {
        AllocatedAction::contains_entry(self, entry_id)
    }
}

impl<A: ContainsEntry> ContainsEntry for Ordered<A> {
    fn contains_entry(&self, entry_id: ActionEntryId) -> bool {
        self.actions().contains_entry(entry_id)
    }
}

impl<A: ContainsEntry> ContainsEntry for Unordered<A> {
    fn contains_entry(&self, entry_id: ActionEntryId) -> bool {
        self.actions().contains_entry(entry_id)
    }
}

impl<A: ContainsEntry> ContainsEntry for Toggle<A> {
    fn contains_entry(&self, entry_id: ActionEntryId) -> bool {
        self.action().contains_entry(entry_id)
    }
}

impl<A: ContainsEntry> ContainsEntry for Sticky<A> {
    fn contains_entry(&self, entry_id: ActionEntryId) -> bool {
        self.action().contains_entry(entry_id)
    }
}

impl<Hold: ContainsEntry, Tap: ContainsEntry> ContainsEntry for HoldTap<Hold, Tap> {
    fn contains_entry(&self, entry_id: ActionEntryId) -> bool {
        self.hold_action().contains_entry(entry_id) || self.tap_action().contains_entry(entry_id)
    }
}

impl<A: ContainsEntry, N: ArrayLength> ContainsEntry for PerLayer<A, N> {
    fn contains_entry(&self, entry_id: ActionEntryId) -> bool {
        self.actions().contains_entry(entry_id)
    }
}

impl<N: ArrayLength> ContainsEntry for GenericArray<AllocatedAction<'static>, N> {
    fn contains_entry(&self, entry_id: ActionEntryId) -> bool {
        self.iter().any(|action| action.contains_entry(entry_id))
    }
}

macro_rules! impl_contains_entry_for_tuples {
    ($num:literal) => {
        seq!(N in 0..=$num {
            #(impl_contains_entry_for_tuples!(@ N);)*
        });
    };
    (@ $num:literal) => {
        seq!(N in 0..$num {
            impl<#(A~N,)*> ContainsEntry for (#(A~N,)*)
            where
                #(A~N: ContainsEntry,)*
            {
                #[allow(unused_variables)]
                fn contains_entry(&self, entry_id: ActionEntryId) -> bool {
                    false #(|| self.N.contains_entry(entry_id))*
                }
            }
        });
    };
}

impl_contains_entry_for_tuples!(16);
