//! Edits of what the Route list does not show: Rules, the Callbacks a Response sends, Data Buckets,
//! Callbacks and TLS.

use mockaw_core::{
    BodyType, Callback, CallbackInvocation, DataBucket, Method, Removed, Rule, RuleOperator,
    RuleTarget, TlsOptions, TlsType,
};

use super::Document;
use super::edit::{clean_path, set};

/// A change to the Rules of the selected Response.
#[derive(Clone, Debug)]
pub enum RuleChange {
    Add,
    Remove(usize),
    /// Moves a Rule one place down or up.
    Step(usize, bool),
    Target(usize, RuleTarget),
    Modifier(usize, String),
    Operator(usize, RuleOperator),
    Value(usize, String),
    Invert(usize, bool),
}

/// A change to the Callbacks the selected Response sends.
#[derive(Clone, Debug)]
pub enum SendChange {
    /// Sends the first Callback of the Environment.
    Add,
    Remove(usize),
    Step(usize, bool),
    /// The UUID of the Callback.
    Choose(usize, String),
    /// Milliseconds.
    Latency(usize, u64),
}

#[derive(Clone, Debug)]
pub enum BucketChange {
    Add,
    /// Copies the selected one.
    Duplicate,
    Step(bool),
    Name(String),
    Documentation(String),
    Value(String),
}

/// A change to the Callbacks of the Environment, or to the selected one.
#[derive(Clone, Debug)]
pub enum CallbackChange {
    Add,
    Duplicate,
    Step(bool),
    Name(String),
    Documentation(String),
    Method(Method),
    Uri(String),
    BodyType(BodyType),
    Body(String),
    FilePath(String),
    SendFileAsBody(bool),
    /// The `id` of a Data Bucket.
    DataBucket(String),
}

#[derive(Clone, Debug)]
pub enum TlsChange {
    Enabled(bool),
    Kind(TlsType),
    PfxPath(String),
    CertPath(String),
    KeyPath(String),
    CaPath(String),
    Passphrase(String),
}

pub(super) fn set_tls(tls: &mut TlsOptions, change: TlsChange) -> bool {
    match change {
        TlsChange::Enabled(on) => set(&mut tls.enabled, on),
        TlsChange::Kind(kind) => set(&mut tls.kind, kind),
        TlsChange::PfxPath(path) => set(&mut tls.pfx_path, path),
        TlsChange::CertPath(path) => set(&mut tls.cert_path, path),
        TlsChange::KeyPath(path) => set(&mut tls.key_path, path),
        TlsChange::CaPath(path) => set(&mut tls.ca_path, path),
        TlsChange::Passphrase(passphrase) => set(&mut tls.passphrase, passphrase),
    }
}

/// Swaps the item at `index` with its neighbour below or above.
fn step<T>(list: &mut [T], index: usize, down: bool) -> bool {
    let to = if down {
        Some(index + 1)
    } else {
        index.checked_sub(1)
    };
    let Some(to) = to.filter(|&to| to < list.len() && index < list.len()) else {
        return false;
    };
    list.swap(index, to);
    true
}

fn remove<T>(list: &mut Vec<T>, index: usize) -> bool {
    let found = index < list.len();
    if found {
        list.remove(index);
    }
    found
}

fn change_rules(rules: &mut Vec<Rule>, change: RuleChange) -> bool {
    let rule = |rules: &mut Vec<Rule>, index, change: &dyn Fn(&mut Rule) -> bool| {
        rules.get_mut(index).is_some_and(change)
    };
    match change {
        RuleChange::Add => {
            rules.push(Rule::new());
            true
        }
        RuleChange::Remove(index) => remove(rules, index),
        RuleChange::Step(index, down) => step(rules, index, down),
        RuleChange::Target(index, target) => rule(rules, index, &|r| set(&mut r.target, target)),
        RuleChange::Modifier(index, text) => {
            rule(rules, index, &|r| set(&mut r.modifier, text.clone()))
        }
        RuleChange::Operator(index, operator) => {
            rule(rules, index, &|r| set(&mut r.operator, operator))
        }
        RuleChange::Value(index, text) => rule(rules, index, &|r| set(&mut r.value, text.clone())),
        RuleChange::Invert(index, on) => rule(rules, index, &|r| set(&mut r.invert, on)),
    }
}

impl Document {
    pub fn selected_bucket(&self) -> Option<&DataBucket> {
        let uuid = self.bucket.as_ref()?;
        self.environment.data.iter().find(|b| &b.uuid == uuid)
    }

    pub fn selected_callback(&self) -> Option<&Callback> {
        let uuid = self.callback.as_ref()?;
        self.environment.callbacks.iter().find(|c| &c.uuid == uuid)
    }

    fn bucket_mut(&mut self) -> Option<&mut DataBucket> {
        let uuid = self.bucket.as_ref()?;
        self.environment.data.iter_mut().find(|b| &b.uuid == uuid)
    }

    pub(super) fn callback_mut(&mut self) -> Option<&mut Callback> {
        let uuid = self.callback.as_ref()?;
        let callbacks = &mut self.environment.callbacks;
        callbacks.iter_mut().find(|c| &c.uuid == uuid)
    }

    pub(super) fn set_rules(&mut self, change: RuleChange) -> bool {
        let response = self.selected_response_mut();
        response.is_some_and(|r| change_rules(&mut r.rules, change))
    }

    pub(super) fn set_sends(&mut self, change: SendChange) -> bool {
        let first = self.environment.callbacks.first().map(|c| c.uuid.clone());
        let Some(response) = self.selected_response_mut() else {
            return false;
        };
        let sends = &mut response.callbacks;
        match change {
            SendChange::Add => first
                .map(|uuid| sends.push(CallbackInvocation::new(uuid)))
                .is_some(),
            SendChange::Remove(index) => remove(sends, index),
            SendChange::Step(index, down) => step(sends, index, down),
            SendChange::Choose(index, uuid) => {
                sends.get_mut(index).is_some_and(|s| set(&mut s.uuid, uuid))
            }
            SendChange::Latency(index, latency) => sends
                .get_mut(index)
                .is_some_and(|s| set(&mut s.latency, latency)),
        }
    }

    pub(super) fn set_bucket(&mut self, change: BucketChange) -> bool {
        let selected = self.bucket.clone();
        let selected = selected.as_deref();
        match change {
            BucketChange::Add => {
                self.bucket = Some(self.environment.add_data_bucket());
                true
            }
            BucketChange::Duplicate => {
                let copy = selected.and_then(|u| self.environment.duplicate_data_bucket(u));
                copy.map(|copy| self.bucket = Some(copy)).is_some()
            }
            BucketChange::Step(down) => {
                selected.is_some_and(|u| self.environment.step_data_bucket(u, down))
            }
            BucketChange::Name(name) => self.bucket_mut().is_some_and(|b| set(&mut b.name, name)),
            BucketChange::Documentation(text) => self
                .bucket_mut()
                .is_some_and(|b| set(&mut b.documentation, text)),
            BucketChange::Value(value) => {
                self.bucket_mut().is_some_and(|b| set(&mut b.value, value))
            }
        }
    }

    /// A change to a property of the selected Callback.
    fn set_callback_property(&mut self, change: CallbackChange) -> bool {
        let Some(callback) = self.callback_mut() else {
            return false;
        };
        match change {
            CallbackChange::Name(name) => set(&mut callback.name, name),
            CallbackChange::Documentation(text) => set(&mut callback.documentation, text),
            CallbackChange::Method(method) => set(&mut callback.method, method),
            CallbackChange::Uri(uri) => set(&mut callback.uri, uri),
            CallbackChange::BodyType(kind) => set(&mut callback.body_type, kind),
            CallbackChange::Body(body) => set(&mut callback.body, body),
            CallbackChange::FilePath(path) => set(&mut callback.file_path, path),
            CallbackChange::SendFileAsBody(on) => set(&mut callback.send_file_as_body, on),
            CallbackChange::DataBucket(id) => set(&mut callback.data_bucket_id, id),
            CallbackChange::Add | CallbackChange::Duplicate | CallbackChange::Step(_) => false,
        }
    }

    pub(super) fn set_callback(&mut self, change: CallbackChange) -> bool {
        let selected = self.callback.clone();
        let selected = selected.as_deref();
        match change {
            CallbackChange::Add => {
                self.callback = Some(self.environment.add_callback());
                true
            }
            CallbackChange::Duplicate => {
                let copy = selected.and_then(|u| self.environment.duplicate_callback(u));
                copy.map(|copy| self.callback = Some(copy)).is_some()
            }
            CallbackChange::Step(down) => {
                selected.is_some_and(|u| self.environment.step_callback(u, down))
            }
            change => self.set_callback_property(change),
        }
    }

    /// Deletes the selected Data Bucket, and says what for the undo notice.
    pub(super) fn delete_bucket(&mut self) -> Option<(Removed, String)> {
        let bucket = self.selected_bucket()?;
        let (uuid, name) = (bucket.uuid.clone(), bucket.name.clone());
        let removed = self.environment.remove_data_bucket(&uuid)?;
        self.bucket = self.environment.data.first().map(|b| b.uuid.clone());
        Some((removed, format!("Data Bucket {name} deleted")))
    }

    pub(super) fn delete_callback(&mut self) -> Option<(Removed, String)> {
        let callback = self.selected_callback()?;
        let (uuid, name) = (callback.uuid.clone(), callback.name.clone());
        let removed = self.environment.remove_callback(&uuid)?;
        self.callback = self.environment.callbacks.first().map(|c| c.uuid.clone());
        Some((removed, format!("Callback {name} deleted")))
    }

    /// The proxy host is kept as typed; a prefix is stored as a Route path is.
    pub(super) fn set_prefix(&mut self, prefix: &str) -> bool {
        set(&mut self.environment.endpoint_prefix, clean_path(prefix))
    }
}

/// Says how many Responses used what was deleted.
pub(super) fn used_note(responses: usize) -> Option<String> {
    match responses {
        0 => None,
        1 => Some("1 Response no longer uses it.".to_owned()),
        count => Some(format!("{count} Responses no longer use it.")),
    }
}
