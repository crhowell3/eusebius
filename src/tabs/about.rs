use gloo_events::EventListener;
use gloo_timers::callback::Timeout;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{HtmlElement, KeyboardEvent};
use yew::prelude::*;

use crate::components::Toast;
use crate::utils::{octoberware, writeText};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const COMMIT: &str = env!("GIT_COMMIT_HASH");

#[derive(Properties, PartialEq)]
pub struct AboutDialogProps {
    /// Called when the dialog should close (Close button, Escape, or a
    /// click outside the dialog).
    pub on_close: Callback<()>,
}

/// Small "About Eusebius" popup, shown over the current screen.
#[function_component(AboutDialog)]
pub fn about_dialog(props: &AboutDialogProps) -> Html {
    let toast_visible = use_state(|| false);
    let close_ref = use_node_ref();

    // Focus the Close button when the dialog opens, and close on Escape.
    {
        let close_ref = close_ref.clone();
        let on_close = props.on_close.clone();
        use_effect_with((), move |()| {
            if let Some(btn) = close_ref.cast::<HtmlElement>() {
                let _ = btn.focus();
            }
            let listener = web_sys::window().and_then(|w| w.document()).map(|doc| {
                EventListener::new(&doc, "keydown", move |event| {
                    if let Some(e) = event.dyn_ref::<KeyboardEvent>()
                        && e.key() == "Escape"
                    {
                        on_close.emit(());
                    }
                })
            });
            move || drop(listener)
        });
    }

    let on_copy = {
        let toast_visible = toast_visible.clone();
        Callback::from(move |_: MouseEvent| {
            toast_visible.set(true);

            let toast_visible = toast_visible.clone();
            Timeout::new(2_000, move || toast_visible.set(false)).forget();

            spawn_local(async move {
                writeText(&format!("eusebius {VERSION}\nCommit: {COMMIT}")).await;
            });
        })
    };

    let close = {
        let on_close = props.on_close.clone();
        Callback::from(move |_: MouseEvent| on_close.emit(()))
    };

    html! {
        <div class="modal-backdrop" onclick={ close.clone() }>
            <div
                class="modal about-modal"
                role="dialog"
                aria-modal="true"
                aria-labelledby="about-title"
                onclick={ Callback::from(|e: MouseEvent| e.stop_propagation()) }
            >
                <img src="assets/64x64.png" alt="" class="about-icon" width="48" height="48" />
                <h2 class="modal-title" id="about-title">{ "Eusebius" }</h2>
                <p class="about-version">{ format!("Version {VERSION}") }</p>

                <dl class="about-details">
                    <div class="about-field">
                        <dd class="about-value">{octoberware()}</dd>
                    </div>
                    <div class="about-field">
                        <dt class="about-label">{ "Author" }</dt>
                        <dd class="about-value">
                            { "Cameron Howell" }
                        </dd>
                    </div>
                    <div class="about-field">
                        <dt class="about-label">{ "Commit" }</dt>
                        <dd class="about-value about-value--mono">{ COMMIT }</dd>
                    </div>
                </dl>

                <div class="modal-actions about-actions">
                    <button class="btn btn-secondary" onclick={ on_copy }>
                        <svg xmlns="http://www.w3.org/2000/svg" width="14" height="14" viewBox="0 0 24 24"
                            fill="none" stroke="currentColor" stroke-width="2"
                            stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                            <rect x="9" y="9" width="13" height="13" rx="2" ry="2"/>
                            <path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/>
                        </svg>
                        { "Copy details" }
                    </button>
                    <button class="btn btn-primary" ref={ close_ref } onclick={ close }>
                        { "Close" }
                    </button>
                </div>

                <Toast message="Copied to clipboard!" visible={ *toast_visible } />
            </div>
        </div>
    }
}
