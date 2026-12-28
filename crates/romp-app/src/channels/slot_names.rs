//! Only RomM snapshot keys change. Keep local files, sync records and old history readable.
use super::{
    ChannelConflict, ChannelRecord, Content, Error, Item, Manifest, Pushed, Run, Snapshot, Target,
    SHARED_SLOTS, STATE_SLOTS,
};
use crate::saves::Keep;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq)]
pub struct SlotChoice {
    /// RomP numbers slots from 1, RomM from 0.
    pub number: usize,
    /// First unused number on RomM, possibly beyond RomP's five slots.
    pub free: usize,
    local_hash: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Renames {
    core: String,
    pairs: Vec<SlotChoice>,
    answers: Vec<Keep>,
}

pub(super) fn has_legacy(current: &Snapshot, core: &str) -> bool {
    current
        .states
        .get(core)
        .is_some_and(|bank| STATE_SLOTS[1..].iter().any(|&key| bank.contains_key(key)))
}

impl Renames {
    pub fn next(&self) -> Option<&SlotChoice> {
        self.pairs.get(self.answers.len())
    }

    pub(super) fn plan(
        current: &Snapshot,
        core: &str,
        here: &Content,
        record: &ChannelRecord,
    ) -> Self {
        let bank = &current.states[core];
        // A slot can be empty on RomM but have an offline change or pending deletion here.
        let mut used: BTreeSet<_> = bank.keys().cloned().collect();
        for (i, &local) in STATE_SLOTS.iter().enumerate().skip(1) {
            if bank.contains_key(local)
                || here.states.contains_key(local)
                || record
                    .states
                    .get(core)
                    .is_some_and(|slots| slots.contains_key(local))
            {
                used.insert(SHARED_SLOTS[i].to_string());
            }
        }
        let mut free = 0;
        let mut pairs = Vec::new();
        for (number, &local) in STATE_SLOTS.iter().enumerate().skip(1) {
            let (Some(old), Some(shared)) = (bank.get(local), bank.get(SHARED_SLOTS[number]))
            else {
                continue;
            };
            if old.content_hash.is_some() && old.content_hash == shared.content_hash {
                continue;
            }
            while used.contains(&free.to_string()) {
                free += 1;
            }
            pairs.push(SlotChoice {
                number,
                free,
                local_hash: here.states.get(local).cloned(),
            });
            free += 1;
        }
        Self {
            core: core.into(),
            pairs,
            answers: Vec::new(),
        }
    }

    pub(super) fn question(&self, current: &Snapshot) -> Option<ChannelConflict> {
        let i = self.next()?.number;
        let bank = &current.states[&self.core];
        let time = |key: &str| {
            let ms = crate::state_names::parse_state_name(&bank.get(key)?.file_name)?.written_ms?;
            Some(crate::sync::iso_utc(
                std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms.try_into().ok()?),
            ))
        };
        Some(ChannelConflict {
            snapshot_id: Some(current.id),
            local: None,
            hardcore: false,
            local_at: time(STATE_SLOTS[i]),
            server_at: time(SHARED_SLOTS[i]),
            renames: Some(Box::new(self.clone())),
        })
    }

    fn renamed(&self, current: &Snapshot) -> Result<BTreeMap<String, String>, Error> {
        let mut bank = BTreeMap::new();
        for (key, state) in &current.states[&self.core] {
            let hash = state
                .content_hash
                .clone()
                .filter(|h| !h.is_empty())
                .ok_or_else(|| Error::Decode("RomM is missing a save state hash".into()))?;
            bank.insert(key.clone(), hash);
        }
        // Each choice keeps one state at the shared number and moves the other out of the way.
        for (pair, keep) in self.pairs.iter().zip(&self.answers) {
            let moved = match keep {
                Keep::Local => SHARED_SLOTS[pair.number],
                Keep::Server => STATE_SLOTS[pair.number],
            };
            let hash = bank.remove(moved).ok_or(Error::Conflict)?;
            if bank.insert(pair.free.to_string(), hash).is_some() {
                return Err(Error::Conflict);
            }
        }
        for (&old, &shared) in STATE_SLOTS.iter().zip(&SHARED_SLOTS).skip(1) {
            if let Some(hash) = bank.remove(old) {
                if bank.get(shared).is_some_and(|other| other != &hash) {
                    return Err(Error::Conflict);
                }
                bank.insert(shared.into(), hash);
            }
        }
        Ok(bank)
    }

    // A copy we just moved is safe on RomM. Replace it here before comparing
    // unrelated changes, even if an in-game save conflict interrupts this sync.
    fn replacements(&self, current: &Snapshot, here: &Content) -> Vec<Item> {
        let bank = &current.states[&self.core];
        self.pairs
            .iter()
            .filter_map(|pair| {
                let local = STATE_SLOTS[pair.number];
                let mine = here.states.get(local);
                let moved = bank[&pair.free.to_string()].content_hash.as_ref();
                (mine.is_none() || mine == moved).then(|| Item::State(local.into()))
            })
            .collect()
    }
}

pub(super) enum Migration {
    Ask(ChannelConflict),
    Continue(Vec<Item>),
}

/// Rename by content hash in one snapshot. The server already has the files and their pictures.
/// Never send a partial bank or apply a choice to a different snapshot.
pub(super) async fn migrate(
    run: &Run<'_>,
    target: &mut Target,
    here: &Content,
    record: &mut ChannelRecord,
    answer: Option<(&Renames, Keep)>,
) -> Result<Migration, Error> {
    let core = &run.game.emulator;
    let Some(current) = target
        .current
        .as_ref()
        .filter(|s| !s.is_hardcore && !run.session.hardcore)
        .filter(|s| has_legacy(s, core))
    else {
        return if answer.is_some() {
            Err(Error::Conflict)
        } else {
            Ok(Migration::Continue(Vec::new()))
        };
    };
    let mut plan = Renames::plan(current, core, here, record);
    if let Some((previous, keep)) = answer {
        if previous.core != plan.core || previous.pairs != plan.pairs {
            return Err(Error::Conflict);
        }
        plan.answers.clone_from(&previous.answers);
        plan.answers.push(keep);
    }
    if let Some(question) = plan.question(current) {
        return Ok(Migration::Ask(question));
    }
    let manifest = Manifest {
        rom_file_id: run.file_id,
        channel_id: target.id.clone(),
        label: target.label.clone(),
        expected_current_id: Some(Some(current.id)),
        states: BTreeMap::from([(core.clone(), plan.renamed(current)?)]),
        emulator: Some(run.game.save_emulator.clone()),
        core: Some(core.clone()),
        core_version: run.session.core_version.map(String::from),
        ..Manifest::default()
    };
    // The chosen state can match our last sync even though the player has just
    // chosen it over a local change. Drop that comparison before sending: RomM
    // may accept the rename even if the reply or the next download is lost.
    // A missing file then comes down, and a third offline copy needs a choice.
    let mut changed = false;
    for pair in &plan.pairs {
        let slot = STATE_SLOTS[pair.number];
        let chosen = &manifest.states[core][SHARED_SLOTS[pair.number]];
        if record.states.get(core).and_then(|held| held.get(slot)) == Some(chosen)
            && here.states.get(slot) != Some(chosen)
        {
            super::set_slot(record, core, slot, None);
            changed = true;
        }
    }
    if changed {
        super::save_record(run.store, run.game, record);
    }
    match run
        .client
        .push_snapshot(run.device_id, &manifest, Vec::new())
        .await?
    {
        Pushed::Created(snapshot) | Pushed::Unchanged(snapshot) => {
            // A partial response must never look like the player deleted a slot.
            let bank = snapshot.states.get(core).ok_or(Error::Conflict)?;
            let expected = &manifest.states[core];
            if bank.len() != expected.len()
                || !expected.iter().all(|(key, hash)| {
                    bank.get(key).and_then(|state| state.content_hash.as_ref()) == Some(hash)
                })
            {
                return Err(Error::Conflict);
            }
            let replacements = plan.replacements(&snapshot, here);
            target.current = Some(snapshot);
            Ok(Migration::Continue(replacements))
        }
        Pushed::Branched { .. } | Pushed::HardcoreRefused => Err(Error::Conflict),
        Pushed::Missing(_) => Err(Error::Decode(
            "RomM could not find a save state to move".into(),
        )),
    }
}
