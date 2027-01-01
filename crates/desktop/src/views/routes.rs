//! The Route list: Folders and Routes in the order of the file, with what can be done to each row.
//! Only the rows in sight are built.

use std::borrow::Cow;

use mockaw_core::{Environment, FolderChild, Place, ResponseMode, Route, RouteType};
use rune::{
    Color, El, Key, KeyEvent, ScrollFade, TextDecoration, TextEdit, Tx, col, el, row, text,
};
use rune_kit::{
    Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit, MenuItem,
    SortableDropOnto, SortableItem, SortableKeyboardMode, SortableList, SortableMove,
    watch_scroll_viewport,
};

use crate::motion;
use crate::state::{Action, Document, Edit, Row, RowItem};
use crate::theme::{Theme, naming, size, space};
use crate::views::commands::{self, Command};
use crate::views::widgets::{
    INSET, MenuAt, OpenMenu, Way, at, at_end, beside, blank, caret, copy_icon, input, late, lens,
    lucide, menu, more_in_row, says, ways, with_keys,
};
use crate::views::{RING, ROW_PADDING, muted, scrolling, send};
use crate::{MenuTarget, Renaming, RowMenu, Window};

/// Points a Route moves to the right for each Folder around it.
const INDENT: f32 = 16.0;
/// The column of the methods, which has room for one [`INDENT`]. So the paths in a Folder are in
/// line with those beside it, and only a Folder in a Folder moves them.
pub(super) const METHOD_WIDTH: f32 = 64.0;
/// The last column of the overview.
const LAST_WIDTH: f32 = 96.0;
/// How much wider the documentation is than what is before it.
const DOCUMENTATION: f32 = 1.25;
const FILTER_WIDTH: f32 = 256.0;
/// What the buttons of a Route take of the inside of its row.
const BUTTONS: f32 = 2.0 * size::SMALL + INSET - ROW_PADDING;
/// The key of the list; the runtime keys each row `{LIST}-item-{uuid}`.
const LIST: &str = "route-list";
const SCROLLED: &str = "route-list-scroll";
const ADD: &str = "add-route";

/// The new Routes a menu offers.
const KINDS: [(&str, RouteType, &rune::Icon, Command); 3] = [
    (
        "HTTP Route",
        RouteType::Http,
        &lucide::ZAP,
        Command::AddHttpRoute,
    ),
    (
        "CRUD Route",
        RouteType::Crud,
        &lucide::DATABASE,
        Command::AddCrudRoute,
    ),
    (
        "WebSocket Route",
        RouteType::Ws,
        &lucide::RADIO,
        Command::AddWebSocketRoute,
    ),
];

/// What a Route is called where its method is shown.
pub(super) fn method_label(route: &Route) -> String {
    match route.kind {
        RouteType::Http => route.method.as_str().to_uppercase(),
        RouteType::Crud => "CRUD".to_owned(),
        RouteType::Ws => "WS".to_owned(),
    }
}

fn open_menu(window: &mut Window, target: MenuTarget, at: MenuAt) {
    window.menu = Some(RowMenu { target, at });
}

/// The key of the row of a Route or Folder, which is what gets the focus.
fn row_key(uuid: &str) -> String {
    format!("{LIST}-item-{uuid}")
}

/// A row of the list. What lies over its end shows on the selected one, on hover and on focus.
struct Line<'a> {
    uuid: &'a str,
    /// What the button of its menu is for.
    name: String,
    content: El,
    /// The button before that of the menu.
    copy: Option<El>,
    /// Whether words reach under the buttons.
    fades: bool,
    selected: bool,
}

/// The `line` with its fill and its buttons.
fn with_buttons(window: &Window, line: Line<'_>, theme: &Theme) -> El {
    let k = &theme.kit;
    let uuid = line.uuid.to_owned();
    let menu = window.menu.as_ref();
    let open = menu.is_some_and(|m| matches!(&m.target, MenuTarget::Row(u) if *u == uuid));
    let key = format!("actions-{uuid}");
    let button = MenuAt::Button(key.clone());
    let press = move |window: &mut Window, _: &mut Tx| {
        open_menu(window, MenuTarget::Row(uuid.clone()), button.clone());
    };
    let more = more_in_row(format!("Actions for {}", line.name), open, press, k).key(key);
    let hovered = theme.hovered(k.c.bg_base);
    let under = if line.selected {
        k.c.surface_raised_hover
    } else {
        hovered
    };
    let buttons = line.copy.into_iter().chain([more]).collect();
    let buttons = late(buttons, under, line.fades, line.selected || open)
        // The row the list focuses is around the group, not in it.
        .group_focus_within(row_key(line.uuid))
        .key(format!("late-{}", line.uuid));
    let row = line
        .content
        .w_full()
        .h(size::CONTROL)
        .px(ROW_PADDING)
        .items_center()
        .radius(k.radius.md)
        .focus_ring_for(row_key(line.uuid), RING, -RING, k.c.border_focus)
        .child(buttons);
    // The list only says which row is selected, it does not paint it.
    let row = if line.selected || open {
        row.fill(under)
    } else {
        row.group_fill(hovered)
            .group_focus_within(row_key(line.uuid))
    };
    let row = col().w_full().hover_group().child(row);
    // The list draws a square ring of its own under all this. It must not show at the corners.
    col()
        .w_full()
        .group_fill(k.c.bg_base)
        .group_focus_within(row_key(line.uuid))
        .child(row)
}

/// The name field of the Folder being renamed. Every keystroke renames; Escape takes it back.
fn name_field(renaming: &Renaming, theme: &Theme) -> El {
    let uuid = renaming.uuid.clone();
    let original = renaming.original.clone();
    let name = lens(|window: &mut Window| window.renaming.as_mut().map(|r| &mut r.edit));
    input(
        &renaming.edit,
        name,
        move |window: &mut Window, name, tx| {
            let edit = Edit::RenameFolder(uuid.clone(), name);
            window.dispatch(Action::Edit(edit), tx);
        },
    )
    .label("Folder name")
    .width(None)
    .on_submit(|window: &mut Window, _| window.renaming = None)
    .on_key(move |window: &mut Window, event: &KeyEvent, tx: &mut Tx| {
        if event.key != Key::Escape {
            return false;
        }
        if let Some(renaming) = window.renaming.take() {
            let edit = Edit::RenameFolder(renaming.uuid, original.clone());
            window.dispatch(Action::Edit(edit), tx);
        }
        true
    })
    .build(&theme.kit)
    .key("folder-name")
}

fn folder_item(window: &Window, row_: &Row, name: &str, open: bool, theme: &Theme) -> El {
    let k = &theme.kit;
    let indent = el().w(f32::from(row_.depth) * INDENT);
    // With the caret as wide as an indent, so that the name starts where its Routes do.
    let content = row().child(indent).child(caret(open, k).mr(space::TIGHT));
    if let Some(renaming) = window.renaming.as_ref().filter(|r| r.uuid == row_.uuid) {
        let field = col()
            .grow(1.0)
            .min_w(0.0)
            .child(name_field(renaming, theme));
        // Not the same element as the row it stands in for.
        let content = content.child(field).key("renaming");
        return content
            .w_full()
            .h(size::CONTROL)
            .px(ROW_PADDING)
            .items_center();
    }
    let title = text(name.to_owned())
        .font(k.ty.ui)
        .color(k.c.text_base)
        .truncate()
        .help_when_truncated(name.to_owned())
        .grow(1.0);
    let line = Line {
        uuid: &row_.uuid,
        name: name.to_owned(),
        content: content.child(title),
        copy: None,
        fades: true,
        selected: false,
    };
    with_buttons(window, line, theme)
}

const DUPLICATE: &str = "Duplicate of an earlier Route";
const OFF: &str = "Off";

/// How a Route picks its Response if not by the Rules, or else how many it has if there are more.
fn picks(route: &Route) -> Option<String> {
    let mode = match route.response_mode {
        Some(ResponseMode::Random) => "Random",
        Some(ResponseMode::Sequential) => "Sequential",
        Some(ResponseMode::DisableRules) => "Rules off",
        Some(ResponseMode::Fallback) => "Fallback",
        None => {
            let count = route.responses.len();
            return (count > 1).then(|| format!("{count} Responses"));
        }
    };
    Some(mode.to_owned())
}

/// What a Route's row says besides its name and documentation, for screen readers.
fn said(document: &Document, route: &Route) -> String {
    let off = document.disabled.contains(&route.uuid).then_some(OFF);
    let twin = document
        .duplicates
        .contains(&route.uuid)
        .then_some(DUPLICATE);
    let words = twin.into_iter().chain(off).map(str::to_owned);
    words.chain(picks(route)).collect::<Vec<_>>().join(", ")
}

/// `path` with a line under each part that a word of `filter` found.
fn found(path: &str, filter: &str, k: &Kit) -> El {
    /// The line, and how far it is from the letters.
    const LINE: f32 = 2.0;
    const BELOW: f32 = 3.0;
    let shown = text(path.to_owned());
    // This keeps the place of every byte.
    let lower = path.to_ascii_lowercase();
    filter.split_whitespace().fold(shown, |shown, word| {
        let word = word.to_ascii_lowercase();
        lower.match_indices(&word).fold(shown, |shown, (start, _)| {
            let line = TextDecoration::underline(start..start + word.len());
            shown.text_decoration(line.color(k.c.border_focus).thickness(LINE).offset(BELOW))
        })
    })
}

/// The path of a Route, and right after it the warning that it is a duplicate. The path is cut
/// before that is.
fn path(document: &Document, route: &Route, ink: Color, theme: &Theme) -> El {
    let k = &theme.kit;
    let path = format!("/{}", route.endpoint);
    let twin = document.duplicates.contains(&route.uuid).then(|| {
        beside(&lucide::TRIANGLE_ALERT, k.c.warning.fg)
            .help(DUPLICATE)
            .key("duplicate")
    });
    let words = found(&path, &document.filter, k)
        .font(k.ty.mono)
        .color(ink)
        .truncate()
        .help_when_truncated(path)
        .shrink();
    row()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::TIGHT)
        .items_center()
        .child(words)
        .children(twin)
}

/// The columns of a Route in the overview after its method and path.
fn columns(route: &Route, off: bool, k: &Kit) -> [El; 2] {
    // It may have several lines.
    let about: Vec<&str> = route.documentation.split_whitespace().collect();
    let about = about.join(" ");
    let documentation = text(about.clone())
        .font(k.ty.ui)
        .color(k.c.text_muted)
        .truncate()
        .help_when_truncated(about)
        .grow(DOCUMENTATION)
        .min_w(0.0);
    let (last, ink) = if off {
        (OFF.to_owned(), k.c.text_faint)
    } else {
        (picks(route).unwrap_or_default(), k.c.text_muted)
    };
    let last = text(last).font(k.ty.ui).color(ink).nowrap().w(LAST_WIDTH);
    [documentation, last]
}

fn route_item(
    window: &Window,
    document: &Document,
    row_: &Row,
    route: &Route,
    theme: &Theme,
) -> El {
    let k = &theme.kit;
    let overview = document.route.is_none();
    let off = document.disabled.contains(&route.uuid);
    let twin = document.duplicates.contains(&route.uuid);
    let ink = |color| if off { k.c.text_faint } else { color };
    let nested = f32::from(row_.depth.min(1)) * INDENT;
    let method = text(method_label(route))
        .font(naming(k))
        .color(ink(theme.method(route.method)))
        .pl(nested)
        .w(METHOD_WIDTH);
    let deeper = el().w(f32::from(row_.depth.saturating_sub(1)) * INDENT);
    let path = path(document, route, ink(k.c.text_base), theme);
    let content = if overview {
        let first = row()
            .grow(1.0)
            .min_w(0.0)
            .items_center()
            .child(deeper)
            .child(method.mr(space::APART))
            .child(path);
        row()
            .gap(space::APART)
            .child(first)
            .children(columns(route, off, k))
    } else {
        let off = off.then(|| text(OFF).font(k.ty.small).color(k.c.text_muted));
        // The buttons lie over this, and never over the warning.
        let end = row()
            .min_w(if twin { BUTTONS } else { 0.0 })
            .justify_end()
            .ml(if off.is_some() || twin {
                space::TIGHT
            } else {
                0.0
            })
            .children(off);
        row().child(deeper).child(method).child(path).child(end)
    };
    let name = format!("{} /{}", method_label(route), route.endpoint);
    let url = window.workspace.selected_environment();
    let url = url.and_then(|environment| environment.url_of(route));
    let copy = url.map(|url| {
        copy_icon(window, &format!("Copy the URL of {name}"), url, k)
            .key(format!("copy-{}", route.uuid))
    });
    let line = Line {
        uuid: &route.uuid,
        name,
        content,
        copy,
        fades: overview || !twin,
        selected: document.route.as_ref() == Some(&route.uuid),
    };
    let item = with_buttons(window, line, theme);
    // Where there is no column for it.
    if overview || route.documentation.is_empty() {
        item
    } else {
        item.help(route.documentation.clone())
    }
}

/// The row at `index` of the list.
fn item(window: &Window, index: usize, theme: &Theme) -> SortableItem {
    let found = window.workspace.document();
    let Some((document, row_)) = found.and_then(|d| Some((d, d.rows.get(index)?))) else {
        return SortableItem::new(format!("gone-{index}"), "", el());
    };
    let uuid = row_.uuid.clone();
    let filtered = !document.filter.trim().is_empty();
    let renaming = window.renaming.as_ref().is_some_and(|r| r.uuid == uuid);
    let (label, said, content, folder) = match row_.item {
        RowItem::Folder { index, open } => {
            let name = &document.environment.folders[index].name;
            let content = folder_item(window, row_, name, open, theme);
            (name.clone(), String::new(), content, Some(open))
        }
        RowItem::Route { index } => {
            let route = &document.environment.routes[index];
            let label = format!("{} /{}", method_label(route), route.endpoint);
            let content = route_item(window, document, row_, route, theme);
            (label, said(document, route), content, None)
        }
    };
    let menu_target = uuid.clone();
    let content = content.on_secondary_press(move |window: &mut Window, at, _| {
        let target = MenuTarget::Row(menu_target.clone());
        open_menu(window, target, MenuAt::Pointer(at));
    });
    let pressed = uuid.clone();
    let action = move || match folder {
        Some(_) => Action::ToggleFolder(pressed.clone()),
        None => Action::SelectRoute(pressed.clone()),
    };
    let selected = document.route.as_deref() == Some(row_.uuid.as_str());
    let item = SortableItem::new(uuid, label, content)
        .description(said)
        .level(u32::from(row_.depth) + 1)
        .selected(selected)
        // Neither a filtered list nor a name being typed can be dragged.
        .draggable(!filtered && !renaming)
        .allow_drop_onto(folder.is_some())
        .on_press(send(action));
    match folder {
        Some(open) => item.expanded(open),
        None => item,
    }
}

/// Alt and an arrow move the focused row: up and down among its siblings, right into the Folder
/// above and left out of its Folder.
fn move_keys(window: &mut Window, event: &KeyEvent, tx: &mut Tx) -> bool {
    let prefix = format!("{LIST}-item-");
    let focused = tx.focused().and_then(|key| key.strip_prefix(&prefix));
    let Some(uuid) = focused.map(str::to_owned).filter(|_| event.mods.alt) else {
        return false;
    };
    let edit = match event.key {
        Key::Up => Edit::Step { uuid, down: false },
        Key::Down => Edit::Step { uuid, down: true },
        Key::Right => Edit::MoveIn(uuid),
        Key::Left => Edit::MoveOut(uuid),
        _ => return false,
    };
    window.dispatch(Action::Edit(edit), tx);
    true
}

/// The list, which starts `above` points under what is over it.
fn list(window: &Window, document: &Document, above: f32, theme: &Theme) -> El {
    let k = &theme.kit;
    let version = (window.workspace.selected, document.version);
    let selected = document.route.as_deref();
    let theme = theme.clone();
    let list = SortableList::new(LIST)
        .tree(true)
        .label("Routes")
        .virtual_rows(
            document.rows.len(),
            size::CONTROL,
            |window: &Window, index| {
                let row_ = window.workspace.document().and_then(|d| d.rows.get(index));
                Cow::Borrowed(row_.map_or("", |r| r.uuid.as_str()))
            },
            move |window: &Window, index| item(window, index, &theme),
        )
        .virtual_row_heights(|_: &Window, _| size::CONTROL)
        .virtual_rows_version(version)
        .virtual_selected_row(selected)
        .reveal_selected(true)
        .scroll_viewport_key(SCROLLED)
        .gap(space::TIGHT)
        .motion(motion::rows(window.sortable.is_active()))
        .keyboard_mode(SortableKeyboardMode::Disabled)
        .state(&window.sortable, |window: &mut Window| &mut window.sortable)
        .on_move_tx(|window: &mut Window, moved: SortableMove, tx: &mut Tx| {
            let edit = Edit::Drop {
                uuid: moved.item_id,
                from: moved.from_index,
                to: moved.to_index,
            };
            window.dispatch(Action::Edit(edit), tx);
        })
        .on_drop_onto_tx(|window: &mut Window, onto: SortableDropOnto, tx: &mut Tx| {
            let folder = Some(onto.target_id);
            for uuid in onto.item_ids {
                let edit = Edit::Move(uuid, Place::End(folder.clone()));
                window.dispatch(Action::Edit(edit), tx);
            }
        })
        .build(k);
    let list = col()
        .key(SCROLLED)
        .w_full()
        .h_full()
        // In line with the filter above.
        .px(space::EDGE - ROW_PADDING)
        .pt(above)
        .pb(space::APART)
        .scroll_fade(ScrollFade::feather(space::NEAR))
        .child(list);
    let list = watch_scroll_viewport(list, LIST);
    col()
        // Keeps the list's state when the "No Route matches." line comes and goes above it.
        .key("list")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .on_key(move_keys)
        .child(scrolling(list, k))
}

/// A menu item that sends an [`Action`] and closes the menu.
fn choice(label: &str, action: impl Fn() -> Action + 'static) -> MenuItem {
    MenuItem::new(label).on_select_tx(move |window: &mut Window, tx: &mut Tx| {
        window.menu = None;
        window.dispatch(action(), tx);
    })
}

fn edit_choice(label: &str, edit: Edit) -> MenuItem {
    choice(label, move || Action::Edit(edit.clone()))
}

/// The same as `command`, whose keys it shows.
fn command_choice(label: &str, command: Command, edit: Edit) -> MenuItem {
    let choice = edit_choice(label, edit);
    match commands::menu_keys(command) {
        Some(keys) => choice.shortcut(keys),
        None => choice,
    }
}

/// What can be added at the root, in groups.
fn add_choices() -> Vec<Vec<MenuItem>> {
    let routes = KINDS.iter().map(|&(name, kind, icon, command)| {
        command_choice(name, command, Edit::AddRoute(kind, None)).icon(icon)
    });
    let folder = edit_choice("Folder", Edit::AddFolder(None)).icon(&lucide::FOLDER);
    vec![routes.collect(), vec![folder]]
}

/// What can be added to a Folder.
fn add_choices_in(folder: &str) -> Vec<MenuItem> {
    let routes = KINDS.iter().map(|&(name, kind, icon, _)| {
        let edit = Edit::AddRoute(kind, Some(folder.to_owned()));
        edit_choice(&format!("Add {name}"), edit).icon(icon)
    });
    let inner = edit_choice("Add Folder", Edit::AddFolder(Some(folder.to_owned())));
    routes.chain([inner.icon(&lucide::FOLDER)]).collect()
}

/// The deletion at the end of a row's menu: the first choice arms it, the second carries it out.
fn delete_choice(window: &Window, uuid: &str) -> MenuItem {
    let key = format!("delete-{uuid}");
    if window.workspace.armed(&key) {
        let edit = Edit::Delete(uuid.to_owned());
        return edit_choice("Confirm delete", edit)
            .icon(&lucide::TRASH_2)
            .danger(true);
    }
    MenuItem::new("Delete")
        .icon(&lucide::TRASH_2)
        .danger(true)
        .close_on_select(false)
        .on_select_tx(move |window: &mut Window, tx: &mut Tx| {
            window.dispatch(Action::Arm(key.clone()), tx);
        })
}

/// What is beside a Route or Folder in the file, and itself.
fn siblings<'a>(environment: &'a Environment, uuid: &str) -> &'a [FolderChild] {
    let folder = environment.folder_of(uuid);
    let folder = environment
        .folders
        .iter()
        .find(|f| Some(f.uuid.as_str()) == folder);
    folder.map_or(&environment.root_children, |folder| &folder.children)
}

fn move_choices(environment: &Environment, uuid: &str) -> Vec<MenuItem> {
    let siblings = siblings(environment, uuid);
    let index = siblings.iter().position(|c| c.uuid == uuid).unwrap_or(0);
    let step = |label: &str, down, icon| {
        let uuid = uuid.to_owned();
        let choice = edit_choice(label, Edit::Step { uuid, down }).icon(icon);
        match at_end(down, index, siblings.len()) {
            Some(why) => choice.help(why).aria_disabled(true),
            None => choice,
        }
    };
    let mut choices = vec![
        step("Move up", false, &lucide::CHEVRON_UP),
        step("Move down", true, &lucide::CHEVRON_DOWN),
    ];
    let before = environment.sibling_before(uuid);
    if before.is_some_and(|before| environment.folders.iter().any(|f| f.uuid == before)) {
        let edit = Edit::MoveIn(uuid.to_owned());
        choices.push(edit_choice("Move into the Folder above", edit).icon(&lucide::FOLDER_INPUT));
    }
    if environment.folder_of(uuid).is_some() {
        let edit = Edit::MoveOut(uuid.to_owned());
        choices.push(edit_choice("Move out of its Folder", edit).icon(&lucide::FOLDER_OUTPUT));
    }
    choices
}

/// The entries of the open menu, in groups.
fn entries(window: &Window, document: &Document, target: &MenuTarget) -> Vec<Vec<MenuItem>> {
    let uuid = match target {
        MenuTarget::Add => return add_choices(),
        MenuTarget::Row(uuid) => uuid,
    };
    let environment = &document.environment;
    if let Some(folder) = environment.folders.iter().find(|f| &f.uuid == uuid) {
        let original = folder.name.clone();
        let target = uuid.clone();
        let rename = MenuItem::new("Rename").icon(&lucide::PENCIL).on_select_tx(
            move |window: &mut Window, tx| {
                window.menu = None;
                window.renaming = Some(Renaming {
                    uuid: target.clone(),
                    edit: TextEdit::new(&original),
                    original: original.clone(),
                });
                tx.focus_when_shown("folder-name", true);
            },
        );
        let toggle = edit_choice("Toggle its Routes", Edit::ToggleRoutesIn(uuid.clone()))
            .icon(&lucide::POWER);
        let delete = if folder.children.is_empty() {
            delete_choice(window, uuid)
        } else {
            MenuItem::new("Delete")
                .icon(&lucide::TRASH_2)
                .description("Only an empty Folder can be deleted")
                .aria_disabled(true)
        };
        return vec![
            add_choices_in(uuid),
            vec![rename, toggle],
            move_choices(environment, uuid),
            vec![delete],
        ];
    }
    route_choices(window, document, uuid)
}

fn route_choices(window: &Window, document: &Document, uuid: &str) -> Vec<Vec<MenuItem>> {
    let (toggle, icon) = if document.disabled.contains(uuid) {
        ("Enable", &lucide::POWER)
    } else {
        ("Disable", &lucide::POWER_OFF)
    };
    let copy = Edit::Duplicate(uuid.to_owned());
    // The keys are for the Route that is shown.
    let copy = if document.route.as_deref() == Some(uuid) {
        command_choice("Duplicate", Command::DuplicateRoute, copy)
    } else {
        edit_choice("Duplicate", copy)
    };
    let elsewhere = {
        let uuid = uuid.to_owned();
        MenuItem::new("Duplicate to Environment…")
            .icon(&lucide::FILE_OUTPUT)
            .on_select_tx(move |window: &mut Window, tx: &mut Tx| {
                window.menu = None;
                // The dialog is about the Route that is shown.
                window.dispatch(Action::SelectRoute(uuid.clone()), tx);
                commands::run(window, Command::DuplicateRouteTo, tx);
            })
    };
    let elsewhere = match commands::targets(&window.workspace).next() {
        Some(_) => elsewhere,
        None => elsewhere
            .help("No other Environment is open.")
            .aria_disabled(true),
    };
    vec![
        vec![
            copy.icon(&lucide::COPY_PLUS),
            elsewhere,
            edit_choice(toggle, Edit::ToggleRoute(uuid.to_owned())).icon(icon),
        ],
        move_choices(&document.environment, uuid),
        vec![delete_choice(window, uuid)],
    ]
}

/// Escape empties the filter.
fn clear_filter(window: &mut Window, event: &KeyEvent, tx: &mut Tx) -> bool {
    let clears = event.key == Key::Escape && !window.form.environment.filter.text.is_empty();
    if clears {
        window.dispatch(Action::Filter(String::new()), tx);
    }
    clears
}

fn filter_field(window: &Window, k: &Kit) -> El {
    input(
        &window.form.environment.filter,
        |window: &mut Window| Some(&mut window.form.environment.filter),
        |window: &mut Window, filter, tx| window.dispatch(Action::Filter(filter), tx),
    )
    .label("Filter the Routes")
    .placeholder("Filter")
    .leading_icon(&lucide::SEARCH)
    .leading_icon_size(size::ICON)
    .on_key(clear_filter)
    .width(None)
    .build(k)
    .key("filter")
}

/// The filter and the button that adds, over the list. In the overview that one has room for words.
fn tools(window: &Window, overview: bool, k: &Kit) -> El {
    let filter = at(filter_field(window, k), "input", |input| {
        let words = "Matches type, method, path and documentation";
        with_keys(input.help(words), Command::Filter)
    });
    let filter = col().min_w(0.0).child(filter);
    let name = "Add a Route or Folder";
    let add = |window: &mut Window| {
        open_menu(window, MenuTarget::Add, MenuAt::Button(ADD.to_owned()));
    };
    let tools = row().w_full().gap(space::NEAR).items_center();
    if overview {
        let add = Button::new("Add Route")
            .icon(&lucide::PLUS)
            .variant(ButtonVariant::Neutral)
            .on_press(add)
            .build(k)
            .label(name)
            .key(ADD);
        return tools
            .pl(space::EDGE)
            .pr(space::APART)
            .justify_between()
            .child(filter.w(FILTER_WIDTH))
            .child(add);
    }
    let add = IconButton::new(&lucide::PLUS)
        .variant(IconButtonVariant::GhostMuted)
        .help(name)
        .on_press(add)
        .build(k)
        .key(ADD);
    tools
        .h(size::HEADER)
        .px(space::NEAR)
        .child(filter.grow(1.0))
        .child(add)
}

/// How many Routes the filter leaves, and the button that empties it.
fn left(document: &Document, overview: bool, k: &Kit) -> El {
    let all = document.environment.routes.len();
    let words = format!("{} of {all} Routes", document.listed());
    let accent = k.c.text_accent;
    let clear = Button::new("Clear")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .label_with(move |font, _| text("Clear").font(font).color(accent))
        .on_press(send(|| Action::Filter(String::new())))
        .build(k)
        .label("Clear the filter")
        .key("clear-filter");
    let line = row()
        .key("left")
        .w_full()
        .pl(space::EDGE)
        .pr(space::NEAR)
        .pb(space::TIGHT)
        .gap(space::TIGHT)
        .items_center()
        .child(text(words).font(k.ty.small).color(k.c.text_muted))
        .child(clear);
    if overview {
        line.pt(space::TIGHT)
    } else {
        line.justify_between()
    }
}

/// What can be added to an Environment without Routes.
const WAYS: [Way; 5] = [
    Way {
        key: "first-http",
        icon: &lucide::ZAP,
        name: "HTTP Route",
        about: "One method and path, with one or more Responses",
        command: Command::AddHttpRoute,
    },
    Way {
        key: "first-crud",
        icon: &lucide::DATABASE,
        name: "CRUD Route",
        about: "Create, read, update and delete over a Data Bucket",
        command: Command::AddCrudRoute,
    },
    Way {
        key: "first-socket",
        icon: &lucide::RADIO,
        name: "WebSocket Route",
        about: "Accepts connections, and answers or streams messages",
        command: Command::AddWebSocketRoute,
    },
    Way {
        key: "first-folder",
        icon: &lucide::FOLDER,
        name: "Folder",
        about: "Groups Routes in the list and changes no path",
        command: Command::AddFolder,
    },
    Way {
        key: "first-import",
        icon: &lucide::FILE_INPUT,
        name: "Import OpenAPI…",
        about: "Adds the Routes of a specification",
        command: Command::ReimportOpenApi,
    },
];

fn no_routes(theme: &Theme) -> El {
    let about = "A Route is a method and a path, and what is sent back.";
    let about = muted(about, theme);
    blank([says("No Routes yet", [about], theme), ways(&WAYS, theme)]).key("no-routes")
}

pub(super) fn view(window: &Window, document: &Document, theme: &Theme, layer: &mut Vec<El>) -> El {
    let k = &theme.kit;
    let overview = document.route.is_none();
    if overview && document.environment.root_children.is_empty() {
        return no_routes(theme);
    }
    let filtered = !document.filter.trim().is_empty();
    let above = if overview || filtered {
        space::NEAR
    } else {
        space::TIGHT
    };
    let nothing = filtered && document.rows.is_empty();
    let nothing = nothing.then(|| muted("No Route matches.", theme).px(space::EDGE).pt(above));
    let column = col()
        .key("routes")
        .w_full()
        .h_full()
        .child(tools(window, overview, k))
        .children(filtered.then(|| left(document, overview, k)))
        .children(nothing)
        .child(list(window, document, above, theme));
    if let Some(RowMenu { target, at }) = &window.menu {
        let open = OpenMenu {
            key: "route-menu",
            label: "Route actions",
            at,
            close: |window| window.menu = None,
        };
        menu(open, entries(window, document, target), k, layer);
    }
    column
}
