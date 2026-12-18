//! Small layout helpers shared by every page.
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::*;
use gpui_kit::*;

/// A message under a form: success, warning or error.
#[derive(Clone, Debug)]
pub enum Note {
    Ok(String),
    Warn(String),
    Err(String),
}

impl Note {
    pub fn view(&self, cx: &App) -> Div {
        let (text, color) = match self {
            Note::Ok(t) => (t, cx.theme().success),
            Note::Warn(t) => (t, cx.theme().warning),
            Note::Err(t) => (t, cx.theme().danger),
        };
        div().text_sm().text_color(color).child(text.clone())
    }
}

pub fn card(title: &str, cx: &App) -> Div {
    div()
        .v_flex()
        .gap_3()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(cx.theme().border)
        .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(title.to_string()))
}

pub fn muted(text: impl Into<SharedString>, cx: &App) -> Div {
    div().text_sm().text_color(cx.theme().muted_foreground).child(text.into())
}

/// A small caption above a control.
pub fn field(label: &str, control: impl IntoElement, cx: &App) -> Div {
    div().v_flex().gap_1().child(muted(label.to_string(), cx)).child(control)
}

pub fn text_field(label: &str, input: &Entity<InputState>, cx: &App) -> Div {
    field(label, Input::new(input), cx)
}

pub fn new_input<T: 'static>(
    window: &mut Window,
    cx: &mut Context<T>,
    placeholder: &str,
    default: &str,
) -> Entity<InputState> {
    let (placeholder, default) = (placeholder.to_string(), default.to_string());
    cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(default))
}

pub fn text_of(input: &Entity<InputState>, cx: &App) -> String {
    input.read(cx).value().to_string()
}

pub fn set_text<T: 'static>(input: &Entity<InputState>, value: &str, window: &mut Window, cx: &mut Context<T>) {
    let value = value.to_string();
    input.update(cx, |s, cx| s.set_value(value, window, cx));
}

/// A table-like row: fixed-width cells so columns line up.
pub fn cells(items: &[(&str, f32)], bold: bool) -> Div {
    let mut row = div().h_flex().gap_3().items_center();
    for (text, width) in items {
        let mut cell = div().w(px(*width)).overflow_hidden().text_sm().child(text.to_string());
        if bold {
            cell = cell.font_weight(FontWeight::SEMIBOLD);
        }
        row = row.child(cell);
    }
    row
}

/// Ask for a file (or folder) and call `then` with it on this entity once chosen.
pub fn pick_path<T: 'static>(
    window: &mut Window,
    cx: &mut Context<T>,
    directory: bool,
    then: impl FnOnce(&mut T, std::path::PathBuf, &mut Window, &mut Context<T>) + 'static,
) {
    let rx = cx.prompt_for_paths(PathPromptOptions {
        files: !directory,
        directories: directory,
        multiple: false,
        prompt: None,
    });
    cx.spawn_in(window, async move |this, cx| {
        if let Ok(Ok(Some(paths))) = rx.await {
            if let Some(path) = paths.into_iter().next() {
                this.update_in(cx, |this, window, cx| then(this, path, window, cx)).ok();
            }
        }
    })
    .detach();
}

/// Ask where to save a file and call `then` with the chosen path.
pub fn pick_save<T: 'static>(
    window: &mut Window,
    cx: &mut Context<T>,
    suggested_name: &str,
    then: impl FnOnce(&mut T, std::path::PathBuf, &mut Window, &mut Context<T>) + 'static,
) {
    let dir = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let rx = cx.prompt_for_new_path(&dir, Some(suggested_name));
    cx.spawn_in(window, async move |this, cx| {
        if let Ok(Ok(Some(path))) = rx.await {
            this.update_in(cx, |this, window, cx| then(this, path, window, cx)).ok();
        }
    })
    .detach();
}
