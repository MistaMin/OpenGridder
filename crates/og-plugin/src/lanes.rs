//! Which hosted parameter each DAW automation slot drives.
//!
//! Every loaded plug-in gets a block of slots, one per parameter it lets a host automate. The
//! block is saved with the session and stays put when plug-ins move or leave, so recorded
//! automation keeps pointing at the same parameter.

use crate::{LoadedSlot, AUTOMATION_SLOTS};

/// A block of automation slots: first slot and count.
pub type Block = (u32, u32);

#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    /// Chain position on the server.
    pub slot: i32,
    /// Parameter index of that plug-in.
    pub param: i32,
    pub name: String,
}

fn wanted(slot: &LoadedSlot) -> u32 {
    slot.params.iter().filter(|p| p.automatable).count() as u32
}

fn overlaps(a: Block, b: Block) -> bool {
    a.0 < b.0.saturating_add(b.1) && b.0 < a.0.saturating_add(a.1)
}

/// Give every plug-in in `loaded` a block. `reserved` blocks belong to saved plug-ins this
/// server does not have. A saved block is kept when it still fits. Returns the number of
/// parameters left without a slot.
pub fn assign(loaded: &mut [LoadedSlot], reserved: &[Block]) -> u32 {
    let mut used: Vec<Block> = reserved.to_vec();
    let mut keep = vec![false; loaded.len()];
    for (slot, keep) in loaded.iter().zip(&mut keep) {
        if let Some(block) = slot.lane {
            let fits = block.1 == wanted(slot)
                && block.0.saturating_add(block.1) <= AUTOMATION_SLOTS as u32
                && !used.iter().any(|other| overlaps(*other, block));
            if fits {
                used.push(block);
                *keep = true;
            }
        }
    }
    let mut missing = 0;
    for (slot, keep) in loaded.iter_mut().zip(keep) {
        if keep {
            continue;
        }
        let count = wanted(slot);
        used.sort_unstable();
        let mut base = 0;
        for block in &used {
            if base + count <= block.0 {
                break;
            }
            base = base.max(block.0 + block.1);
        }
        if count > 0 && base + count <= AUTOMATION_SLOTS as u32 {
            slot.lane = Some((base, count));
            used.push((base, count));
        } else {
            slot.lane = None;
            missing += count;
        }
    }
    missing
}

/// The slot table of an assigned chain: entry `n` is automation slot `n`.
pub fn table(loaded: &[LoadedSlot]) -> Vec<Option<Lane>> {
    let mut table = Vec::new();
    for (index, slot) in loaded.iter().enumerate() {
        let Some((base, count)) = slot.lane else { continue };
        let end = (base + count) as usize;
        if table.len() < end {
            table.resize(end, None);
        }
        for (offset, param) in slot.params.iter().filter(|p| p.automatable).take(count as usize).enumerate() {
            table[base as usize + offset] = Some(Lane {
                slot: index as i32,
                param: param.idx,
                name: format!("{}: {}", slot.name, param.name),
            });
        }
    }
    table
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RemoteParam;

    fn plugin(name: &str, params: usize) -> LoadedSlot {
        let param = |idx: usize| RemoteParam { idx: idx as i32, name: format!("p{idx}"), automatable: idx != 1, ..Default::default() };
        LoadedSlot { name: name.into(), params: (0..params).map(param).collect(), ..Default::default() }
    }

    #[test]
    fn every_automatable_parameter_gets_a_slot_that_survives_reordering() {
        let mut chain = vec![plugin("A", 3), plugin("B", 600)];
        assert_eq!(assign(&mut chain, &[]), 0);
        assert_eq!((chain[0].lane, chain[1].lane), (Some((0, 2)), Some((2, 599))));
        let map = table(&chain);
        assert_eq!(map.iter().flatten().count(), 601);
        assert_eq!(map[1], Some(Lane { slot: 0, param: 2, name: "A: p2".into() }), "parameter 1 is not automatable");
        chain.swap(0, 1);
        assign(&mut chain, &[]);
        assert_eq!(table(&chain)[1], Some(Lane { slot: 1, param: 2, name: "A: p2".into() }));
        // A new plug-in fills the gap a removed one left, around a missing plug-in's block.
        chain.pop();
        chain.push(plugin("C", 2));
        chain.push(plugin("D", 9));
        assign(&mut chain, &[(1, 1)]);
        assert_eq!((chain[1].lane, chain[2].lane), (Some((0, 1)), Some((601, 8))), "block 1 stays reserved");
    }

    #[test]
    fn a_full_pool_reports_what_does_not_fit() {
        let mut chain = vec![plugin("big", AUTOMATION_SLOTS + 1), plugin("more", 11)];
        assert_eq!(assign(&mut chain, &[]), 10);
        assert_eq!(chain[1].lane, None);
    }
}
