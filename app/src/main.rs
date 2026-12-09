extern crate gpui_kit as gpui;

use gpui::*;

struct Hello;

impl Render for Hello {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child("Lattice")
    }
}

fn main() {
    gpui::application()
        .with_assets(gpui::assets::AllAssets)
        .run(|cx| {
            gpui::init(cx);
            gpui::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Hello)).unwrap();
        });
}
