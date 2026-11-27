//! Buckets contain packed slot numbers; resizing only reads the saved key hashes.
use hashbrown::HashTable;

#[derive(Clone, Default)]
pub(in crate::storage) struct KeyIndex {
    hashes: Vec<u64>,
    slots: HashTable<usize>,
}

impl KeyIndex {
    pub(in crate::storage) fn push(&mut self, hash: u64) {
        let slot = self.hashes.len();
        self.hashes.push(hash);
        self.slots
            .insert_unique(hash, slot, |&slot| self.hashes[slot]);
    }

    pub(super) fn candidates(&self, hash: u64) -> impl Iterator<Item = usize> + '_ {
        // HashTable can return slots matching only its short control hash.
        self.slots
            .iter_hash(hash)
            .copied()
            .filter(move |&slot| self.hashes[slot] == hash)
    }

    pub(in crate::storage) fn swap_remove(&mut self, slot: usize) {
        let last = self.hashes.len() - 1;
        self.slots
            .find_entry(self.hashes[slot], |&s| s == slot)
            .expect("every indexed slot has a bucket")
            .remove();
        if slot != last {
            *self
                .slots
                .find_mut(self.hashes[last], |&s| s == last)
                .expect("the final slot has a bucket") = slot;
        }
        self.hashes.swap_remove(slot);
    }
}
