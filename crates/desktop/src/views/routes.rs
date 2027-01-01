//! The Route list: Folders and Routes in the order of the file, with what can be done to each row.
//! Only the rows in sight are built.

use std::borrow::Cow;

use mockaw_core::{Environment, Place, ResponseMode, Route, RouteType};
use rune::{Color, El, Key, KeyEvent, TextEdit, Tx, col, el, row, text};
use rune_kit::{
    Badge, Button, ButtonVariant, Kit, MenuItem, SortableDropOnto, SortableItem,
    SortableKeyboardMode, SortableList, SortableMove, watch_scroll_viewport,
};

use crate::motion;
use crate::state::{Action, Document, Edit, Row, RowItem};
use crate::theme::{Theme, size, space};
use crate::views::commands::{self, Command};
use crate::views::widgets::{
    CARET, MenuAt, OpenMenu, at, beside, caret, delete_choice, input, lens, lucide, mark, menu,
    more, on_hover, with_keys,
};
use crate::views::{ROW_PADDING, column_title, muted, scrolling, send};
use crate::{MenuTarget, Renaming, RowMenu, Window};

/// Points a Route moves to the right for each Folder around it.
const INDENT: f32 = 16.0;
const ROUTE_HEIGHT: f32 = 28.0;
/// Of a Route with a second line: its documentation, or that it is a duplicate.
const NOTED_HEIGHT: f32 = 44.0;
const FOLDER_HEIGHT: f32 = 28.0;
/// The width of a method, so that the paths of a list start in one line.
pub(super) const METHOD_WIDTH: f32 = 52.0;
/// The key of the list; the runtime keys each row `{LIST}-item-{uuid}`.
const LIST: &str = "route-list";
const SCROLLED: &str = "route-list-scroll";

/// The new Routes a menu offers, in Mockoon's order.
const KINDS: [(&str, RouteType, &rune::Icon); 3] = [
    ("CRUD Route", RouteType::Crud, &lucide::DATABASE),
    ("HTTP Route", RouteType::Http, &lucide::ZAP),
    ("WebSocket Route", RouteType::Ws, &lucide::RADIO),
];

/// What a Route is called where its method is shown.
pub(super) fn method_label(route: &Route) -> String {
    match route.kind {
        RouteType::Http => route.method.as_str().to_uppercase(),
        RouteType::Crud => "CRUD".to_owned(),
        RouteType::Ws => "WS".to_owned(),
    }
}

/// Opens the menu of a row, or of the Route that is shown.
pub(super) fn open_menu(window: &mut Window, target: MenuTarget, at: MenuAt) {
    window.menu = Some(RowMenu { target, at });
}

/// The button of a row's menu. Away from the selected row it shows on hover and on focus; it is
/// always there for the keyboard and for assistive technology.
fn actions_button(uuid: &str, name: &str, selected: bool, theme: &Theme) -> El {
    let k = &theme.kit;
    let target = uuid.to_owned();
    let key = format!("actions-{uuid}");
    let at = MenuAt::Button(key.clone());
    let open = move |window: &mut Window, _: &mut Tx| {
        open_menu(window, MenuTarget::Row(target.clone()), at.clone());
    };
    // Higher than the line it is in, which it must not push apart.
    let button = more(format!("Actions for {name}"), open, k)
        .my(-4.0)
        .key(key);
    on_hover(button, selected)
        // The row the list focuses is around the group, not in it.
        .group_focus_within(format!("{LIST}-item-{uuid}"))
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
    let title = match window.renaming.as_ref().filter(|r| r.uuid == row_.uuid) {
        Some(renaming) => name_field(renaming, theme),
        None => text(name.to_owned())
            .font(k.ty.small_medium)
            .color(k.c.text_base)
            .truncate()
            .help_when_truncated(name.to_owned()),
    };
    row()
        .w_full()
        .h(FOLDER_HEIGHT)
        // With the caret as wide as an indent, so that the name starts where its Routes do.
        .gap(INDENT - CARET)
        .items_center()
        .child(caret(open, k))
        .child(col().grow(1.0).min_w(0.0).child(title))
        .child(actions_button(&row_.uuid, name, false, theme))
}

const DUPLICATE: &str = "Duplicate of an earlier Route";
const DISABLED: &str = "Disabled";

/// The second line of a Route's row, if it has one.
fn note<'a>(document: &Document, route: &'a Route) -> Option<&'a str> {
    let note = if document.duplicates.contains(&route.uuid) {
        DUPLICATE
    } else {
        route.documentation.as_str()
    };
    (!note.is_empty()).then_some(note)
}

/// How a Route picks its Response if not by the Rules, or else how many it has: as shown on its
/// row in `color` and as said.
fn picks(route: &Route, color: Color, k: &Kit) -> Option<(El, String)> {
    let (glyph, said) = match route.response_mode {
        Some(ResponseMode::Random) => (&lucide::SHUFFLE, "Random Responses"),
        Some(ResponseMode::Sequential) => (&lucide::REPEAT, "Sequential Responses"),
        Some(ResponseMode::DisableRules) => (&lucide::LIST_X, "Rules off"),
        Some(ResponseMode::Fallback) => (&lucide::LIST_END, "Fallback mode"),
        None => {
            let count = route.responses.len();
            let badge = || Badge::new(count.to_string()).color(color).build(k);
            return (count > 1).then(|| (badge().a11y_hidden(), format!("{count} Responses")));
        }
    };
    Some((mark(glyph, said, color), said.to_owned()))
}

/// The marks of a Route's row, as said.
fn marks(document: &Document, route: &Route, k: &Kit) -> Option<String> {
    let disabled = document.disabled.contains(&route.uuid);
    let picks = picks(route, k.c.text_muted, k).map(|(_, said)| said);
    match (disabled, picks) {
        (true, Some(picks)) => Some(format!("{DISABLED}, {picks}")),
        (true, None) => Some(DISABLED.to_owned()),
        (false, picks) => picks,
    }
}

fn row_height(document: &Document, row_: &Row) -> f32 {
    match row_.item {
        RowItem::Folder { .. } => FOLDER_HEIGHT,
        RowItem::Route { index } => match note(document, &document.environment.routes[index]) {
            Some(_) => NOTED_HEIGHT,
            None => ROUTE_HEIGHT,
        },
    }
}

fn note_line(note: &str, dim: Option<Color>, k: &Kit) -> El {
    let duplicate = note == DUPLICATE;
    let color = dim.unwrap_or(if duplicate {
        k.c.warning.fg
    } else {
        k.c.text_muted
    });
    let words = text(note.to_owned())
        .font(k.ty.small)
        .color(color)
        .truncate()
        .min_w(0.0);
    row()
        .w_full()
        .gap(space::TIGHT)
        .items_center()
        .children(duplicate.then(|| beside(&lucide::TRIANGLE_ALERT, color).key("duplicate")))
        .child(words)
}

fn route_item(document: &Document, route: &Route, selected: bool, theme: &Theme) -> El {
    let k = &theme.kit;
    let disabled = document.disabled.contains(&route.uuid);
    // All of a disabled Route but the icon that says so.
    let dim = disabled.then_some(k.c.text_faint);
    let path = format!("/{}", route.endpoint);
    let note = note(document, route);
    let title = row()
        .w_full()
        .gap(space::NEAR)
        .items_center()
        .child(
            text(method_label(route))
                .font(k.ty.small_medium)
                .color(dim.unwrap_or(theme.method(route.method)))
                .w(METHOD_WIDTH),
        )
        .child(
            text(path.clone())
                .font(k.ty.mono)
                .color(dim.unwrap_or(k.c.text_base))
                .truncate()
                .help_when_truncated(path.clone())
                .grow(1.0),
        )
        // Read out as the row's description, not as part of its name.
        .children(picks(route, dim.unwrap_or(k.c.text_muted), k).map(|(shown, _)| shown))
        // Last, so that these are in one column whatever else a row has.
        .children(disabled.then(|| mark(&lucide::POWER_OFF, DISABLED, k.c.text_base)))
        .child(actions_button(
            &route.uuid,
            &format!("{} {path}", method_label(route)),
            selected,
            theme,
        ));
    let height = if note.is_some() {
        NOTED_HEIGHT
    } else {
        ROUTE_HEIGHT
    };
    let note = note.map(|note| note_line(note, dim, k));
    col()
        .w_full()
        .h(height)
        .justify_center()
        .gap(2.0)
        .child(title)
        .children(note)
}

/// The row at `index` of the list.
fn item(window: &Window, index: usize, theme: &Theme) -> SortableItem {
    let found = window.workspace.document();
    let Some((document, row_)) = found.and_then(|d| Some((d, d.rows.get(index)?))) else {
        return SortableItem::new(format!("gone-{index}"), "", el());
    };
    let uuid = row_.uuid.clone();
    let selected = document.route.as_deref() == Some(row_.uuid.as_str());
    let filtered = !document.filter.trim().is_empty();
    let renaming = window.renaming.as_ref().is_some_and(|r| r.uuid == uuid);
    let mut said = None;
    let (label, content, folder) = match row_.item {
        RowItem::Folder { index, open } => {
            let name = &document.environment.folders[index].name;
            let content = folder_item(window, row_, name, open, theme);
            (name.clone(), content, Some(open))
        }
        RowItem::Route { index } => {
            let route = &document.environment.routes[index];
            let label = format!("{} /{}", method_label(route), route.endpoint);
            said = marks(document, route, &theme.kit);
            (label, route_item(document, route, selected, theme), None)
        }
    };
    let menu_target = uuid.clone();
    let k = &theme.kit;
    let content = row()
        .w_full()
        .hover_group()
        .px(ROW_PADDING)
        .child(el().w(f32::from(row_.depth) * INDENT))
        .child(col().grow(1.0).min_w(0.0).child(content))
        .on_secondary_press(move |window: &mut Window, at, _| {
            let target = MenuTarget::Row(menu_target.clone());
            open_menu(window, target, MenuAt::Pointer(at));
        });
    // The list only says which row is selected, it does not paint it.
    let content = if selected {
        content.radius(k.radius.md).fill(k.c.surface_raised_hover)
    } else {
        content
    };
    let pressed = uuid.clone();
    let action = move || match folder {
        Some(_) => Action::ToggleFolder(pressed.clone()),
        None => Action::SelectRoute(pressed.clone()),
    };
    let item = SortableItem::new(uuid, label, content)
        .level(u32::from(row_.depth) + 1)
        .selected(selected)
        // Neither a filtered list nor a name being typed can be dragged.
        .draggable(!filtered && !renaming)
        .allow_drop_onto(folder.is_some())
        .on_press(send(action));
    let item = match said {
        Some(said) => item.description(said),
        None => item,
    };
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

fn list(window: &Window, document: &Document, theme: &Theme) -> El {
    let k = &theme.kit;
    let version = (window.workspace.selected, document.version);
    let selected = document.route.as_deref();
    let theme = theme.clone();
    let list = SortableList::new(LIST)
        .tree(true)
        .label("Routes")
        .virtual_rows(
            document.rows.len(),
            ROUTE_HEIGHT,
            |window: &Window, index| {
                let row_ = window.workspace.document().and_then(|d| d.rows.get(index));
                Cow::Borrowed(row_.map_or("", |r| r.uuid.as_str()))
            },
            move |window: &Window, index| item(window, index, &theme),
        )
        .virtual_row_heights(|window: &Window, index| {
            let document = window.workspace.document()?;
            Some(row_height(document, document.rows.get(index)?))
        })
        .virtual_rows_version(version)
        .virtual_selected_row(selected)
        .reveal_selected(true)
        .scroll_viewport_key(SCROLLED)
        .gap(1.0)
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
        // In line with the heading and the filter above.
        .px(space::EDGE - ROW_PADDING)
        .child(list);
    let list = watch_scroll_viewport(list, LIST);
    col()
        // Keeps the list's state when the "No Routes" line comes and goes above it.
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

fn add_choices(folder: Option<&str>, prefix: &str) -> Vec<MenuItem> {
    let mut choices: Vec<MenuItem> = KINDS
        .iter()
        .map(|&(name, kind, icon)| {
            let edit = Edit::AddRoute(kind, folder.map(str::to_owned));
            edit_choice(&format!("{prefix}{name}"), edit).icon(icon)
        })
        .collect();
    let edit = Edit::AddFolder(folder.map(str::to_owned));
    choices.push(edit_choice(&format!("{prefix}Folder"), edit).icon(&lucide::FOLDER));
    choices
}

fn delete_row(window: &Window, uuid: &str) -> MenuItem {
    delete_choice(window, format!("delete-{uuid}"), |words| {
        edit_choice(words, Edit::Delete(uuid.to_owned()))
    })
}

fn move_choices(environment: &Environment, uuid: &str) -> Vec<MenuItem> {
    let step = |down| Edit::Step {
        uuid: uuid.to_owned(),
        down,
    };
    let mut choices = vec![
        edit_choice("Move up", step(false)).icon(&lucide::CHEVRON_UP),
        edit_choice("Move down", step(true)).icon(&lucide::CHEVRON_DOWN),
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
        MenuTarget::Add => return vec![add_choices(None, "")],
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
            delete_row(window, uuid)
        } else {
            MenuItem::new("Delete")
                .icon(&lucide::TRASH_2)
                .description("Only an empty Folder can be deleted")
                .aria_disabled(true)
        };
        return vec![
            add_choices(Some(uuid), "Add "),
            vec![rename, toggle],
            move_choices(environment, uuid),
            vec![delete],
        ];
    }
    let (toggle, icon) = if document.disabled.contains(uuid) {
        ("Enable", &lucide::POWER)
    } else {
        ("Disable", &lucide::POWER_OFF)
    };
    // The dialog copies the Route that is shown.
    let elsewhere = document.route.as_ref() == Some(uuid)
        && commands::available(&window.workspace, Command::DuplicateRouteTo);
    let elsewhere = elsewhere.then(|| {
        MenuItem::new("Duplicate to Environment…")
            .icon(&lucide::FILE_OUTPUT)
            .on_select(|window: &mut Window| {
                window.menu = None;
                window.duplicating = true;
            })
    });
    let mut copies =
        vec![edit_choice("Duplicate", Edit::Duplicate(uuid.clone())).icon(&lucide::COPY_PLUS)];
    copies.extend(elsewhere);
    copies.push(edit_choice(toggle, Edit::ToggleRoute(uuid.clone())).icon(icon));
    vec![
        copies,
        move_choices(environment, uuid),
        vec![delete_row(window, uuid)],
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
    .clear_button()
    .on_action(|window: &mut Window, tx| window.dispatch(Action::Filter(String::new()), tx))
    .on_key(clear_filter)
    .width(None)
    .build(k)
    .key("filter")
}

/// The menu of a row, or of the Route that is shown, while it is open.
pub(super) fn row_menu(window: &Window, document: &Document, theme: &Theme, layer: &mut Vec<El>) {
    if let Some(RowMenu { target, at }) = &window.menu {
        let open = OpenMenu {
            key: "route-menu",
            label: "Route actions",
            at,
            close: |window| window.menu = None,
        };
        menu(open, entries(window, document, target), &theme.kit, layer);
    }
}

pub(super) fn view(window: &Window, document: &Document, theme: &Theme) -> El {
    let k = &theme.kit;
    let title = row()
        .w_full()
        .px(space::EDGE)
        .items_center()
        .justify_between()
        .child(column_title("Routes", theme))
        .child(
            Button::new("Add")
                .icon(&lucide::PLUS)
                .variant(ButtonVariant::Neutral)
                .on_press(|window: &mut Window| {
                    let at = MenuAt::Button("add-route".to_owned());
                    open_menu(window, MenuTarget::Add, at);
                })
                .build(k)
                .label("Add a Route or Folder")
                .key("add-route"),
        );
    let empty = document.rows.is_empty().then(|| {
        let words = if document.filter.trim().is_empty() {
            "No Routes"
        } else {
            "No Route matches the filter"
        };
        muted(words, theme).px(space::EDGE)
    });
    col()
        .key("routes")
        .w_full()
        .h_full()
        .pt(space::FIELD)
        .gap(space::NEAR)
        .child(title)
        .child(col().w_full().px(space::EDGE).child(at(
            filter_field(window, k),
            "input",
            |input| {
                let words = "Matches type, method, path and documentation";
                with_keys(input.help(words), Command::Filter)
            },
        )))
        .children(empty)
        .child(list(window, document, theme))
}
