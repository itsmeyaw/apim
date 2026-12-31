//! The references between the parts of an Environment, which are all by UUID.

use std::collections::{HashMap, HashSet};

use crate::model::{ChildType, Environment, Extra, FolderChild, KeyOrder};
use crate::schema::new_uuid;

impl Environment {
    /// Gives a new UUID to the Environment, Data Buckets, Routes, Responses and Folders whose UUID
    /// is already in `seen`, then adds them all to it, so that no two open Environments share one.
    /// The first holder of a UUID in this Environment keeps the references to it. Also removes
    /// references to nothing and lists what nothing refers to at the end of the root.
    pub fn renew_duplicate_uuids(&mut self, seen: &mut HashSet<String>) {
        let mut claim = |uuid: &mut String| {
            if !seen.insert(uuid.clone()) {
                *uuid = new_uuid();
                seen.insert(uuid.clone());
            }
        };
        let mut holders = HashSet::new();
        let mut renamed = HashMap::new();
        let mut claim_referenced = |kind, uuid: &mut String, claim: &mut dyn FnMut(&mut String)| {
            let old = uuid.clone();
            claim(uuid);
            if holders.insert((kind, old.clone())) && *uuid != old {
                renamed.insert((kind, old), uuid.clone());
            }
        };

        claim(&mut self.uuid);
        self.data.iter_mut().for_each(|data| claim(&mut data.uuid));
        for route in &mut self.routes {
            claim_referenced(ChildType::Route, &mut route.uuid, &mut claim);
            route.responses.iter_mut().for_each(|r| claim(&mut r.uuid));
        }
        for folder in &mut self.folders {
            claim_referenced(ChildType::Folder, &mut folder.uuid, &mut claim);
        }

        let folder_children = self.folders.iter_mut().flat_map(|f| &mut f.children);
        for child in folder_children.chain(&mut self.root_children) {
            if let Some(new) = renamed.get(&(child.kind, child.uuid.clone())) {
                child.uuid.clone_from(new);
            }
        }
        self.repair_references();
    }

    fn repair_references(&mut self) {
        let mut folders: HashSet<String> = self.folders.iter().map(|f| f.uuid.clone()).collect();
        let mut routes: HashSet<String> = self.routes.iter().map(|r| r.uuid.clone()).collect();
        let mut first_reference = |child: &FolderChild| match child.kind {
            ChildType::Route => routes.remove(&child.uuid),
            ChildType::Folder => folders.remove(&child.uuid),
        };
        for folder in &mut self.folders {
            folder.children.retain(&mut first_reference);
        }
        self.root_children.retain(&mut first_reference);

        let orphan = |kind, uuid: &String| FolderChild {
            kind,
            uuid: uuid.clone(),
            extra: Extra::default(),
            key_order: KeyOrder::default(),
        };
        let orphan_folders = self.folders.iter().filter(|f| folders.contains(&f.uuid));
        let orphan_routes = self.routes.iter().filter(|r| routes.contains(&r.uuid));
        self.root_children.extend(
            orphan_folders
                .map(|f| orphan(ChildType::Folder, &f.uuid))
                .chain(orphan_routes.map(|r| orphan(ChildType::Route, &r.uuid))),
        );
    }
}
