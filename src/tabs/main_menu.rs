use gloo_events::{EventListener, EventListenerOptions};
use yew::prelude::*;

use crate::actions::{Action, GROUPS, SEARCH_ONLY};
use crate::components::AboutDialog;
use crate::utils::invoke;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::spawn_local;

/// Groups (and their actions) that match the current search, in display order.
fn visible_groups(query: &str) -> Vec<(&'static str, Vec<Action>)> {
    let searching = !query.trim().is_empty();
    GROUPS
        .iter()
        .chain(searching.then_some(&SEARCH_ONLY))
        .filter_map(|g| {
            let items: Vec<Action> = g
                .actions
                .iter()
                .copied()
                .filter(|a| a.matches(query))
                .collect();
            (!items.is_empty()).then_some((g.label, items))
        })
        .collect()
}

#[derive(Properties, PartialEq)]
pub struct MainMenuProps {
    pub open_tab: Callback<(String, String)>,
}

#[function_component(MainMenu)]
pub fn main_menu(props: &MainMenuProps) -> Html {
    let query = use_state(String::new);
    let active = use_state(|| 0usize);
    let show_about = use_state(|| false);

    let groups = visible_groups(&query);
    let flat: Vec<Action> = groups.iter().flat_map(|(_, a)| a.iter().copied()).collect();
    let active_idx = (*active).min(flat.len().saturating_sub(1));

    let run = {
        let open_tab = props.open_tab.clone();
        let show_about = show_about.clone();
        Callback::from(move |action: Action| match action {
            // About is a popup over the menu, not a tab.
            Action::About => show_about.set(true),
            Action::Exit => spawn_local(async move {
                let _ = invoke("exit_app", JsValue::UNDEFINED).await;
            }),
            _ => open_tab.emit((action.id().to_string(), action.label().to_string())),
        })
    };

    let close_about = {
        let show_about = show_about.clone();
        Callback::from(move |()| show_about.set(false))
    };

    {
        let run = run.clone();
        use_effect_with((), move |()| {
            let document = web_sys::window().and_then(|w| w.document());
            let listener = document.map(|doc| {
                EventListener::new_with_options(
                    &doc,
                    "keydown",
                    EventListenerOptions::enable_prevent_default(),
                    move |event| {
                        let Some(e) = event.dyn_ref::<KeyboardEvent>() else {
                            return;
                        };
                        if !(e.ctrl_key() || e.meta_key()) || e.alt_key() || e.shift_key() {
                            return;
                        }
                        if let Some(action) = Action::from_shortcut(&e.key()) {
                            e.prevent_default();
                            run.emit(action);
                        }
                    },
                )
            });
            move || drop(listener)
        });
    }

    let mut row = 0usize;
    let list = groups
        .iter()
        .map(|(label, actions)| {
            let items = actions
                .iter()
                .map(|&action| {
                    let idx = row;
                    row = row.saturating_add(1);
                    let is_active = idx == active_idx;
                    let onclick = {
                        let run = run.clone();
                        Callback::from(move |_| run.emit(action))
                    };
                    let onmouseenter = {
                        let active = active.clone();
                        Callback::from(move |_| active.set(idx))
                    };
                    html! {
                        <button
                            key={action.id()}
                            id={format!("action-{}", action.id())}
                            class={classes!("item", is_active.then_some("active"))}
                            role="option"
                            aria-selected={is_active.to_string()}
                            tabindex="-1"
                            {onclick}
                            {onmouseenter}
                        >
                            <span class="item-label">
                                <span class="item-dot" aria-hidden="true"></span>
                                { action.label() }
                            </span>
                            if let Some(sc) = action.shortcut_label() {
                                <kbd>{ sc }</kbd>
                            }
                        </button>
                    }
                })
                .collect::<Html>();
            html! {
                <div role="group" aria-label={*label} key={*label}>
                    <div class="group-label" aria-hidden="true">{ *label }</div>
                    { items }
                </div>
            }
        })
        .collect::<Html>();

    let footer_btn = |action: Action, extra: Option<&'static str>| {
        let run = run.clone();
        html! {
            <button
                class={classes!("link-btn", extra)}
                onclick={Callback::from(move |_| run.emit(action))}
            >
                { if action == Action::About { "About" } else { action.label() } }
            </button>
        }
    };

    html! {
        <div class="menu-panel">
            <div class="menu-header">
                <h2 class="menu-title">{"Control Panel"}</h2>
                <p class="menu-subtitle">{"Select an action to get started"}</p>
            </div>
            <div class="list" id="action-list" role="listbox" aria-label="Actions">
                if flat.is_empty() {
                    <div class="empty">{ format!("No actions match \u{201c}{}\u{201d}", *query) }</div>
                } else {
                    { list }
                }
            </div>
            <footer class="palette-footer">
                <div class="footer-links">
                    { footer_btn(Action::Settings, None) }
                    { footer_btn(Action::About, None) }
                </div>
                { footer_btn(Action::Exit, Some("danger")) }
            </footer>

            if *show_about {
                <AboutDialog on_close={ close_about } />
            }
        </div>
    }
}
