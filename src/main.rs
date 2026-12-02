pub mod actions;
mod app;
pub mod components;
pub mod tabs;
pub mod utils;

use app::App;

fn main() {
    console_error_panic_hook::set_once();
    yew::Renderer::<App>::new().render();
}
