mod admin;
mod marks;
mod results;
mod seating;
mod ui;

use std::sync::Arc;

use crate::marks_store::Store;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::*;
use gpui_kit::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Seating,
    Results,
    Marks,
    Admin,
}

pub struct AppView {
    page: Page,
    seating: Entity<seating::SeatingPage>,
    results: Entity<results::ResultsPage>,
    marks: Entity<marks::MarksPage>,
    admin: Entity<admin::AdminPage>,
}

impl AppView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = Arc::new(Store::from_env());
        Self {
            page: Page::Seating,
            seating: cx.new(|cx| seating::SeatingPage::new(store.clone(), window, cx)),
            results: cx.new(|cx| results::ResultsPage::new(store.clone(), window, cx)),
            marks: cx.new(|cx| marks::MarksPage::new(store.clone(), window, cx)),
            admin: cx.new(|cx| admin::AdminPage::new(store.clone(), window, cx)),
        }
    }

    fn tab(&self, id: &'static str, label: &'static str, page: Page, cx: &mut Context<Self>) -> Button {
        let b = Button::new(id).label(label).on_click(cx.listener(move |this, _, _, cx| {
            this.page = page;
            cx.notify();
        }));
        if self.page == page { b.primary() } else { b.outline() }
    }
}

impl Render for AppView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match self.page {
            Page::Seating => self.seating.clone().into_any_element(),
            Page::Results => self.results.clone().into_any_element(),
            Page::Marks => self.marks.clone().into_any_element(),
            Page::Admin => self.admin.clone().into_any_element(),
        };
        div()
            .v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                div()
                    .h_flex()
                    .gap_2()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(div().text_lg().font_weight(FontWeight::BOLD).mr_4().child("Exam Seating"))
                    .child(self.tab("t-seat", "Seating Plan", Page::Seating, cx))
                    .child(self.tab("t-res", "Result Analysis", Page::Results, cx))
                    .child(self.tab("t-marks", "Marks Entry", Page::Marks, cx))
                    .child(self.tab("t-admin", "Admin", Page::Admin, cx)),
            )
            .child(div().flex_1().min_h_0().child(body))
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
        for page in [Page::Seating, Page::Results, Page::Marks, Page::Admin] {
            app.update(vcx, |a, cx| {
                a.page = page;
                cx.notify();
            });
            vcx.draw(point(px(0.), px(0.)), size(px(1180.), px(820.)), |_, _| div().size_full().child(app.clone()));
        }
    }
}
