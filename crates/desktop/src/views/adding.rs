//! Puts the keyboard in what was added, in the field that matters most there.

use rune::{Key, KeyEvent, TextEdit, Tx};

use super::routes;
use crate::state::{
    Action, BucketChange, CallbackChange, Edit, HeaderChange, HeaderList, RuleChange, SendChange,
};
use crate::{Renaming, Window};

/// What the user adds. What comes by itself, as from a file or a recording, is not in here.
#[derive(Clone, Copy)]
pub(crate) enum New {
    Route,
    Folder,
    Response,
    Bucket,
    Callback,
    Header(HeaderList),
    Rule,
    /// A Callback that the Response sends.
    Send,
}

impl New {
    /// What `action` adds, if it does.
    pub(crate) fn of(action: &Action) -> Option<Self> {
        let Action::Edit(edit) = action else {
            return None;
        };
        match edit {
            Edit::AddRoute(..) | Edit::Duplicate(_) => Some(Self::Route),
            Edit::AddFolder(_) => Some(Self::Folder),
            Edit::AddResponse | Edit::DuplicateResponse => Some(Self::Response),
            Edit::Bucket(BucketChange::Add | BucketChange::Duplicate) => Some(Self::Bucket),
            Edit::Callback(CallbackChange::Add | CallbackChange::Duplicate) => Some(Self::Callback),
            Edit::Headers(list, HeaderChange::Add) => Some(Self::Header(*list)),
            Edit::Rules(RuleChange::Add) => Some(Self::Rule),
            Edit::Sends(SendChange::Add) => Some(Self::Send),
            _ => None,
        }
    }
}

/// The key of a `field` whose text is selected, so that typing replaces it.
fn whole(field: &mut TextEdit, key: &str) -> String {
    field.set_selection(0, field.text.len());
    key.to_owned()
}

/// Shows the name of a Folder as a field and returns that.
pub(super) fn rename<'a>(
    window: &'a mut Window,
    uuid: &str,
    tx: &mut Tx,
) -> Option<&'a mut TextEdit> {
    let document = window.workspace.document()?;
    let folder = (document.environment.folders.iter()).find(|f| f.uuid == uuid)?;
    let renaming = Renaming {
        uuid: folder.uuid.clone(),
        edit: TextEdit::new(&folder.name),
        original: folder.name.clone(),
    };
    // Only the rows in sight are built.
    tx.scroll_into_view(routes::row_key(uuid));
    tx.focus_when_shown(routes::NAME, true);
    Some(&mut window.renaming.insert(renaming).edit)
}

/// Gives the keyboard to the `new` thing, which is the last of its kind or the one shown.
pub(crate) fn fill(window: &mut Window, new: New, tx: &mut Tx) {
    let form = &mut window.form;
    let key = match new {
        New::Folder => {
            let document = window.workspace.document();
            let folder = document.and_then(|d| d.environment.folders.last());
            let uuid = folder.map(|folder| folder.uuid.clone());
            let name = uuid.and_then(|uuid| rename(window, &uuid, tx));
            if let Some(name) = name {
                whole(name, routes::NAME);
            }
            return;
        }
        New::Route => whole(&mut form.route.path, "path"),
        New::Response => whole(&mut form.response.label, "response-label"),
        New::Bucket => whole(&mut form.bucket.name, "bucket-name"),
        New::Callback => whole(&mut form.callback.name, "callback-name"),
        New::Header(list) => {
            let index = form.headers(list).len().saturating_sub(1);
            format!("header-{list:?}-{index}-Name")
        }
        New::Rule => {
            let index = form.response.rules.len().saturating_sub(1);
            format!("rule-modifier-{index}")
        }
        New::Send => {
            let index = form.response.delays.len().saturating_sub(1);
            format!("send-{index}-trigger")
        }
    };
    tx.focus_when_shown_and_reveal(key, true);
}

/// Lets Escape in the name of a thing go to the thing itself, which has this `key`.
pub(super) fn escape_to(key: String) -> impl Fn(&mut Window, &KeyEvent, &mut Tx) -> bool {
    move |_, event, tx| {
        let leaves = event.key == Key::Escape;
        if leaves {
            tx.focus(key.clone(), true);
        }
        leaves
    }
}
