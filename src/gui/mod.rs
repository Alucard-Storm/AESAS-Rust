mod admin;
mod marks;
mod results;
mod saved;
mod seating;
mod ui;

use std::sync::Arc;

use crate::marks_store::Store;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::*;
use gpui_kit::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Seating,
    Results,
    Saved,
    Marks,
    Admin,
}

impl Page {
    const ALL: [(Page, &'static str, IconName); 5] = [
        (Page::Seating, "Seating Plan", IconName::LayoutDashboard),
        (Page::Results, "Result Analysis", IconName::ChartPie),
        (Page::Saved, "Saved Students", IconName::Inbox),
        (Page::Marks, "Marks Entry", IconName::FileText),
        (Page::Admin, "Admin", IconName::Settings),
    ];

    fn title(self) -> &'static str {
        Self::ALL.iter().find(|(p, ..)| *p == self).map_or("", |(_, t, _)| t)
    }
}

pub struct AppView {
    page: Page,
    /// The navigation drawer floats over the page instead of pushing it aside.
    nav_open: bool,
    focus: FocusHandle,
    _remember_size: Subscription,
    seating: Entity<seating::SeatingPage>,
    results: Entity<results::ResultsPage>,
    saved: Entity<saved::SavedPage>,
    marks: Entity<marks::MarksPage>,
    admin: Entity<admin::AdminPage>,
}

impl AppView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = Arc::new(Store::from_env());
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self {
            page: Page::Seating,
            nav_open: false,
            focus,
            _remember_size: cx.observe_window_bounds(window, |_, window, _| {
                if !window.is_maximized() && !window.is_fullscreen() {
                    let b = window.bounds().size;
                    crate::settings::update(|s| s.window = Some((f32::from(b.width), f32::from(b.height))));
                }
            }),
            seating: cx.new(|cx| seating::SeatingPage::new(store.clone(), window, cx)),
            results: cx.new(|cx| results::ResultsPage::new(store.clone(), window, cx)),
            saved: cx.new(|cx| saved::SavedPage::new(window, cx)),
            marks: cx.new(|cx| marks::MarksPage::new(store.clone(), window, cx)),
            admin: cx.new(|cx| admin::AdminPage::new(store.clone(), window, cx)),
        }
    }

    fn toggle_nav(&mut self, cx: &mut Context<Self>) {
        self.nav_open = !self.nav_open;
        cx.notify();
    }

    fn goto(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        self.nav_open = false;
        cx.notify();
    }

    fn menu_button(&self, id: &'static str, cx: &mut Context<Self>) -> Button {
        Button::new(id)
            .ghost()
            .icon(IconName::Menu)
            .tooltip(if self.nav_open { "Close navigation" } else { "Open navigation" })
            .on_click(cx.listener(|this, _, _, cx| this.toggle_nav(cx)))
    }

    /// One nav entry: icon only in the rail, icon and label in the drawer. Left-aligned on one spine.
    fn nav_item(&self, page: Page, label: &'static str, icon: IconName, wide: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let on = self.page == page;
        let accent = cx.theme().accent;
        let row = div()
            .id(SharedString::from(format!("nav-{wide}-{label}")))
            .h_flex()
            .items_center()
            .gap_3()
            .h(px(36.))
            .px_2()
            .rounded_md()
            .cursor_pointer()
            .hover(move |s| s.bg(accent))
            .on_click(cx.listener(move |this, _, _, cx| this.goto(page, cx)))
            .child(Icon::new(icon).size_4());
        let row = if wide {
            row.w_full().child(div().text_sm().child(label))
        } else {
            row.w(px(36.)).justify_center().tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
        };
        if on { row.bg(accent).font_weight(FontWeight::SEMIBOLD) } else { row }
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match self.page {
            Page::Seating => self.seating.clone().into_any_element(),
            Page::Results => self.results.clone().into_any_element(),
            Page::Saved => self.saved.clone().into_any_element(),
            Page::Marks => self.marks.clone().into_any_element(),
            Page::Admin => self.admin.clone().into_any_element(),
        };
        let rail = div()
            .v_flex()
            .items_center()
            .gap_3()
            .w(px(56.))
            .h_full()
            .flex_shrink_0()
            .py_2()
            .bg(cx.theme().sidebar)
            .border_r_1()
            .border_color(cx.theme().border)
            .child(self.menu_button("menu-rail", cx))
            .child(div().v_flex().gap_0p5().children(
                Page::ALL.map(|(p, t, i)| self.nav_item(p, t, i, false, cx)),
            ))
            .child(div().flex_1())
            .child(
                Button::new("theme")
                    .ghost()
                    .icon(if cx.theme().is_dark() { IconName::Sun } else { IconName::Moon })
                    .tooltip(if cx.theme().is_dark() { "Light theme" } else { "Dark theme" })
                    .on_click(cx.listener(|_, _, window, cx| {
                        let dark = !cx.theme().is_dark();
                        Theme::change(if dark { ThemeMode::Dark } else { ThemeMode::Light }, Some(window), cx);
                        crate::settings::update(|s| s.dark = dark);
                        cx.notify();
                    })),
            );
        let header = div()
            .h_flex()
            .h(px(52.))
            .flex_shrink_0()
            .items_center()
            .px_6()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(self.page.title()));
        let mut root = div()
            .id("app")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                let key = e.keystroke.key.as_str();
                if key == "escape" && this.nav_open {
                    return this.toggle_nav(cx);
                }
                if !e.keystroke.modifiers.secondary(cx) {
                    return;
                }
                match key {
                    "1" => this.goto(Page::Seating, cx),
                    "2" => this.goto(Page::Results, cx),
                    "3" => this.goto(Page::Saved, cx),
                    "4" => this.goto(Page::Marks, cx),
                    "5" => this.goto(Page::Admin, cx),
                    "g" if this.page == Page::Seating => this.seating.update(cx, |p, cx| p.try_generate(cx)),
                    "s" if this.page == Page::Marks => this.marks.update(cx, |p, cx| p.try_save(window, cx)),
                    _ => {}
                }
            }))
            .relative()
            .h_flex()
            .w_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(rail)
            .child(div().v_flex().flex_1().min_w_0().h_full().child(header).child(div().flex_1().min_h_0().child(body)));
        if self.nav_open {
            self.focus.focus(window, cx);
            root = root
                .child(
                    div()
                        .id("scrim")
                        .absolute()
                        .inset_0()
                        .bg(cx.theme().overlay)
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_nav(cx))),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .w(px(232.))
                        .v_flex()
                        .gap_3()
                        .p_2()
                        .bg(cx.theme().popover)
                        .border_r_1()
                        .border_color(cx.theme().border)
                        .shadow_lg()
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap_2()
                                .child(self.menu_button("menu-drawer", cx))
                                .child(div().font_weight(FontWeight::BOLD).child("AESAS")),
                        )
                        .child(div().v_flex().gap_0p5().children(
                            Page::ALL.map(|(p, t, i)| self.nav_item(p, t, i, true, cx)),
                        )),
                );
        }
        div()
            .v_flex()
            .size_full()
            .child(TitleBar::new().child("AESAS · Automatic Exam Seating Arrangement System"))
            .child(root.flex_1().min_h_0())
    }
}

#[cfg(test)]
mod tests {
    use super::{AppView, Page};
    use gpui_kit::{div, point, px, size, ParentElement as _, Styled as _, TestAppContext};

    #[gpui_kit::test]
    fn every_page_draws(cx: &mut TestAppContext) {
        cx.update(|cx| gpui_kit::init(cx));
        let (app, vcx) = cx.add_window_view(|window, cx| AppView::new(window, cx));
        for page in [Page::Seating, Page::Results, Page::Saved, Page::Marks, Page::Admin] {
            app.update(vcx, |a, cx| {
                a.page = page;
                cx.notify();
            });
            vcx.draw(point(px(0.), px(0.)), size(px(1180.), px(820.)), |_, _| div().size_full().child(app.clone()));
        }
        vcx.update(|_, cx| gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx));
        app.update(vcx, |a, cx| a.toggle_nav(cx));
        vcx.draw(point(px(0.), px(0.)), size(px(1180.), px(820.)), |_, _| div().size_full().child(app.clone()));
    }
}
