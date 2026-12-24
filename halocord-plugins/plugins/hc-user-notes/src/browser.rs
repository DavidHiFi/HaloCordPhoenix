use std::collections::BTreeMap;

use crate::exports::sunbird::plugin::ui_handler::Event;
use crate::sunbird::plugin::ui::{
    Align, ButtonStyle, Component, Decorator, Input, InputStyle, Mounted, Node, Scroll, Space,
    Stack, Text, TextStyle, open_page, toast,
};

use crate::{Edit, button, logic, next_tag, ui_error};

const PAGE_SIZE: usize = 8;

enum Action {
    Previous,
    Next,
    Edit(u64),
}

enum View {
    Results(Vec<(u32, Action)>),
    Editor {
        edit: Edit,
        input: u32,
        save: u32,
        back: u32,
    },
}

pub(super) struct Browser {
    _mounted: Mounted,
    root: Node,
    root_tag: u32,
    search: Node,
    search_tag: u32,
    body: Node,
    view: View,
    query: String,
    index: usize,
}

fn column(gap: Space, tag: u32) -> Result<Node, String> {
    Node::create(
        tag,
        &Component::Column(Stack {
            gap,
            align: Align::Stretch,
            wrap: false,
        }),
    )
    .map_err(ui_error)
}

fn text(parent: &Node, value: String, style: TextStyle) -> Result<(), String> {
    let node = Node::create(
        0,
        &Component::Text(Text {
            value,
            style,
            color: None,
        }),
    )
    .map_err(ui_error)?;
    parent.insert(&node, None);
    Ok(())
}

fn result_button(
    actions: &mut Vec<(u32, Action)>,
    parent: &Node,
    label: &str,
    action: Action,
) -> Result<(), String> {
    let tag = next_tag();
    parent.insert(&button(label, tag, ButtonStyle::Secondary)?, None);
    actions.push((tag, action));
    Ok(())
}

fn results(
    notes: &BTreeMap<u64, String>,
    query: &str,
    index: usize,
) -> Result<(Node, View, usize), String> {
    let page = logic::result_page(notes, query, index, PAGE_SIZE);
    let body = column(Space::Md, 0)?;
    if page.rows.is_empty() {
        let empty = if notes.is_empty() {
            "No saved notes yet."
        } else {
            "No notes match."
        };
        text(&body, empty.to_owned(), TextStyle::Muted)?;
    }

    let mut actions = Vec::new();
    if !page.rows.is_empty() {
        let list = Node::create(
            0,
            &Component::Scroll(Scroll {
                max_height: Some(360),
                columns: 1,
            }),
        )
        .map_err(ui_error)?;
        for (id, note) in page.rows {
            let row = column(Space::Xs, 0)?;
            text(&row, format!("User ID {id}"), TextStyle::Label)?;
            text(&row, logic::preview(note), TextStyle::Body)?;
            result_button(&mut actions, &row, "Edit note", Action::Edit(id))?;
            list.insert(&row, None);
        }
        body.insert(&list, None);
    }

    if page.count > 1 {
        let controls = Node::create(
            0,
            &Component::Row(Stack {
                gap: Space::Sm,
                align: Align::Center,
                wrap: true,
            }),
        )
        .map_err(ui_error)?;
        if page.index > 0 {
            result_button(&mut actions, &controls, "Previous", Action::Previous)?;
        }
        text(
            &controls,
            format!("Page {} of {}", page.index + 1, page.count),
            TextStyle::Muted,
        )?;
        if page.index + 1 < page.count {
            result_button(&mut actions, &controls, "Next", Action::Next)?;
        }
        body.insert(&controls, None);
    }

    Ok((body, View::Results(actions), page.index))
}

impl Browser {
    pub(super) fn open(notes: &BTreeMap<u64, String>, query: String) -> Result<Self, String> {
        let root_tag = next_tag();
        let root = column(Space::Md, root_tag)?;
        let search_tag = next_tag();
        let search = Node::create(
            search_tag,
            &Component::Input(Input {
                initial: query.clone(),
                placeholder: "Search note text or user ID".to_owned(),
                style: InputStyle::Search,
                multiline: false,
            }),
        )
        .map_err(ui_error)?;
        let (body, view, index) = results(notes, &query, 0)?;
        root.insert(&search, None);
        root.insert(&body, None);
        let mounted = open_page("Notes Data", &root).map_err(ui_error)?;
        Ok(Self {
            _mounted: mounted,
            root,
            root_tag,
            search,
            search_tag,
            body,
            view,
            query,
            index,
        })
    }

    fn show_results(&mut self, notes: &BTreeMap<u64, String>, index: usize) -> Result<(), String> {
        let (body, view, index) = results(notes, &self.query, index)?;
        if matches!(self.view, View::Editor { .. }) {
            self.root.insert(&self.search, Some(&self.body));
        }
        self.root.remove(&self.body);
        self.root.insert(&body, None);
        self.body = body;
        self.view = view;
        self.index = index;
        Ok(())
    }

    pub(super) fn refresh(&mut self, notes: &BTreeMap<u64, String>) -> Result<(), String> {
        if matches!(self.view, View::Results(_)) {
            self.show_results(notes, self.index)?;
        }
        Ok(())
    }

    fn show_editor(&mut self, edit: Edit) -> Result<(), String> {
        let body = column(Space::Sm, 0)?;
        text(&body, format!("User ID {}", edit.user), TextStyle::Label)?;
        let input = next_tag();
        body.insert(&edit.input(input)?, None);
        let controls = Node::create(
            0,
            &Component::Row(Stack {
                gap: Space::Sm,
                align: Align::Center,
                wrap: true,
            }),
        )
        .map_err(ui_error)?;
        let save = next_tag();
        let back = next_tag();
        controls.insert(&button("Save note", save, ButtonStyle::Primary)?, None);
        controls.insert(&button("Cancel", back, ButtonStyle::Secondary)?, None);
        body.insert(&controls, None);
        self.root.remove(&self.search);
        self.root.remove(&self.body);
        self.root.insert(&body, None);
        self.body = body;
        self.view = View::Editor {
            edit,
            input,
            save,
            back,
        };
        Ok(())
    }

    /// True when the host dismissed this browser.
    pub(super) fn event(
        &mut self,
        tag: u32,
        event: Event,
        session: logic::Session,
        notes: &mut BTreeMap<u64, String>,
        decor: Option<&Decorator>,
    ) -> Result<bool, String> {
        if tag == self.root_tag && matches!(event, Event::Dismissed) {
            if let View::Editor { edit, .. } = &mut self.view {
                edit.close(session, notes, decor);
            }
            return Ok(true);
        }

        match (&mut self.view, event) {
            (View::Results(_), Event::Input(query) | Event::Submit(query))
                if tag == self.search_tag && query != self.query =>
            {
                self.query = query;
                self.show_results(notes, 0)?;
            }
            (View::Results(actions), Event::Press) => {
                match actions
                    .iter()
                    .find(|(key, _)| *key == tag)
                    .map(|(_, action)| action)
                {
                    Some(Action::Previous) => {
                        self.show_results(notes, self.index.saturating_sub(1))?
                    }
                    Some(Action::Next) => self.show_results(notes, self.index + 1)?,
                    Some(Action::Edit(user)) => {
                        let user = *user;
                        if let Some(original) = notes.get(&user) {
                            self.show_editor(Edit::new(user, Some(original.clone())))?;
                        } else {
                            self.show_results(notes, self.index)?;
                        }
                    }
                    None => {}
                }
            }
            (View::Editor { edit, input, .. }, Event::Input(draft) | Event::Submit(draft))
                if tag == *input =>
            {
                edit.draft = draft;
            }
            (View::Editor { edit, save, .. }, Event::Press) if tag == *save => {
                if edit.apply(session, notes, decor, false) {
                    self.show_results(notes, self.index)?;
                    toast("Note saved");
                }
            }
            (View::Editor { back, .. }, Event::Press) if tag == *back => {
                self.show_results(notes, self.index)?;
            }
            _ => {}
        }
        Ok(false)
    }
}
