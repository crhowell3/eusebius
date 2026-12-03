//! Add Baptism form. A member is chosen from everyone in Eusebius who has
//! no baptism record yet; their name and family ID come from that choice.
//! Someone who isn't a member is entered by name.

use serde::Serialize;
use serde_wasm_bindgen::to_value;
use wasm_bindgen_futures::spawn_local;
use web_sys::{HtmlInputElement, HtmlTextAreaElement, KeyboardEvent};
use yew::prelude::*;

use crate::components::icons::Plus;
use crate::utils::{self, fetch_records, format_date, invoke, is_valid_date};
use models::{Baptism, BaptismCandidate, GenericAction};

/// Most matches listed at once; typing narrows the rest.
const MAX_RESULTS: usize = 50;

#[derive(Serialize)]
struct AddBaptismArgs {
    baptism: Baptism,
}

async fn add_baptism(baptism: Baptism) -> Result<(), String> {
    let args = to_value(&AddBaptismArgs { baptism }).map_err(|e| e.to_string())?;
    let _ = invoke("add_baptism", args)
        .await
        .map_err(|e| e.as_string().unwrap_or_else(|| "Unknown error".to_string()))?;

    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Who {
    Member,
    NotMember,
}

fn role_label(role: &str) -> &'static str {
    match role {
        "head" => "Head of household",
        "spouse" => "Spouse",
        "child" => "Child",
        _ => "Member",
    }
}

fn details_valid(b: &Baptism) -> bool {
    is_valid_date(&b.date_baptized) && !b.witness.trim().is_empty() && !b.location.trim().is_empty()
}

#[derive(Properties, PartialEq)]
pub struct BaptismsFormProps {
    pub on_baptism_added: Callback<()>,
}

#[function_component(BaptismsForm)]
#[allow(clippy::too_many_lines)]
pub fn baptisms_form(props: &BaptismsFormProps) -> Html {
    let form_error = use_state(|| None::<String>);
    let new_baptism = use_reducer(Baptism::default);
    let who = use_state(|| Who::Member);
    let candidates = use_state(Vec::<BaptismCandidate>::new);
    let chosen = use_state(|| None::<BaptismCandidate>);
    let query = use_state(String::new);
    let active = use_state(|| 0_usize);

    // People without a baptism record. Reloaded when the search is focused,
    // so a baptism deleted in the table makes that person available again.
    let load_candidates = {
        let candidates = candidates.clone();
        Callback::from(move |()| {
            let candidates = candidates.clone();
            spawn_local(async move {
                if let Ok(list) = fetch_records::<BaptismCandidate>("get_baptism_candidates").await
                {
                    candidates.set(list);
                }
            });
        })
    };
    {
        let load_candidates = load_candidates.clone();
        use_effect_with((), move |()| load_candidates.emit(()));
    }

    let matches: Vec<BaptismCandidate> = candidates
        .iter()
        .filter(|c| c.matches(&query))
        .take(MAX_RESULTS)
        .cloned()
        .collect();
    let active_index = (*active).min(matches.len().saturating_sub(1));

    let on_change_date_baptized = utils::callback_factories::make_form_formatted_callback(
        new_baptism.dispatcher(),
        "date_baptized",
        format_date,
        |name, value| GenericAction::SetField { name, value },
    );

    let handle_baptism_change = {
        let new_baptism = new_baptism.dispatcher();
        Callback::from(move |e: InputEvent| {
            let field = e
                .target_dyn_into::<HtmlInputElement>()
                .map(|el| (el.name(), el.value()))
                .or_else(|| {
                    e.target_dyn_into::<HtmlTextAreaElement>()
                        .map(|el| (el.name(), el.value()))
                });

            let Some((name, value)) = field else {
                return;
            };
            new_baptism.dispatch(GenericAction::SetField { name, value });
        })
    };

    let choose = {
        let chosen = chosen.clone();
        let query = query.clone();
        let form_error = form_error.clone();
        Callback::from(move |c: BaptismCandidate| {
            chosen.set(Some(c));
            query.set(String::new());
            form_error.set(None);
        })
    };

    let on_query = {
        let query = query.clone();
        let active = active.clone();
        Callback::from(move |e: InputEvent| {
            if let Some(input) = e.target_dyn_into::<HtmlInputElement>() {
                query.set(input.value());
                active.set(0);
            }
        })
    };

    // Arrow keys move through the matches, Enter picks one.
    let on_query_key = {
        let query = query.clone();
        let choose = choose.clone();
        let matches = matches.clone();
        Callback::from(move |e: KeyboardEvent| {
            let len = matches.len();
            match e.key().as_str() {
                "ArrowDown" if len > 0 => {
                    e.prevent_default();
                    active.set(active_index.saturating_add(1).checked_rem(len).unwrap_or(0));
                }
                "ArrowUp" if len > 0 => {
                    e.prevent_default();
                    active.set(
                        active_index
                            .checked_sub(1)
                            .unwrap_or_else(|| len.saturating_sub(1)),
                    );
                }
                "Enter" => {
                    if let Some(c) = matches.get(active_index) {
                        e.prevent_default();
                        choose.emit(c.clone());
                    }
                }
                "Escape" => query.set(String::new()),
                _ => {}
            }
        })
    };

    let set_who = |value: Who| {
        let who = who.clone();
        let form_error = form_error.clone();
        Callback::from(move |_: MouseEvent| {
            who.set(value);
            form_error.set(None);
        })
    };

    let to_submit: Option<Baptism> = match *who {
        Who::Member => chosen.as_ref().map(|c| Baptism {
            person_id: Some(c.person_id),
            family_id: c.family_id.clone(),
            first_name: c.first_name.clone(),
            last_name: c.last_name.clone(),
            ..(*new_baptism).clone()
        }),
        Who::NotMember => {
            let b = Baptism {
                person_id: None,
                family_id: String::new(),
                ..(*new_baptism).clone()
            };
            (!b.first_name.trim().is_empty() && !b.last_name.trim().is_empty()).then_some(b)
        }
    }
    .filter(details_valid);

    let handle_submit = {
        let form_error = form_error.clone();
        let new_baptism = new_baptism.dispatcher();
        let chosen = chosen.clone();
        let on_baptism_added = props.on_baptism_added.clone();
        let load_candidates = load_candidates.clone();
        let to_submit = to_submit.clone();
        Callback::from(move |_: MouseEvent| {
            let Some(baptism) = to_submit.clone() else {
                return;
            };
            let form_error = form_error.clone();
            let new_baptism = new_baptism.clone();
            let chosen = chosen.clone();
            let on_baptism_added = on_baptism_added.clone();
            let load_candidates = load_candidates.clone();
            spawn_local(async move {
                match add_baptism(baptism).await {
                    Ok(()) => {
                        new_baptism.dispatch(GenericAction::Reset);
                        chosen.set(None);
                        form_error.set(None);
                        load_candidates.emit(());
                        on_baptism_added.emit(());
                    }
                    Err(e) => form_error.set(Some(e)),
                }
            });
        })
    };

    let chosen_view = |c: &BaptismCandidate| {
        let chosen = chosen.clone();
        html! {
            <div class="person-chosen">
                <div class="person-option-text">
                    <span class="person-option-name">{ c.name() }</span>
                    <span class="person-option-meta">
                        { format!("Family {} · {} · {} household", c.family_id, role_label(&c.role), c.household_name) }
                    </span>
                </div>
                <button
                    type="button"
                    class="btn btn-ghost btn-sm"
                    onclick={ Callback::from(move |_: MouseEvent| chosen.set(None)) }
                >
                    { "Change" }
                </button>
            </div>
        }
    };

    let search_view = || {
        let active_id = matches
            .get(active_index)
            .map(|c| format!("baptism-person-{}", c.person_id))
            .unwrap_or_default();
        html! {
            <>
                <div class="form">
                    <input
                        id="baptism-person-search"
                        type="text"
                        class="form-input"
                        placeholder="Name or family ID"
                        autoComplete="off"
                        role="combobox"
                        aria-expanded="true"
                        aria-controls="baptism-person-results"
                        aria-activedescendant={ active_id }
                        value={ (*query).clone() }
                        oninput={ on_query }
                        onkeydown={ on_query_key }
                        onfocus={ {
                            let load_candidates = load_candidates.clone();
                            Callback::from(move |_: FocusEvent| load_candidates.emit(()))
                        } }
                    />
                    <label for="baptism-person-search" class="form-label">{ "Find a member" }</label>
                </div>
                <div class="person-results" id="baptism-person-results" role="listbox" aria-label="Members without a baptism record">
                    if candidates.is_empty() {
                        <div class="person-results-empty">{ "Every member record has an associated baptism record." }</div>
                    } else if matches.is_empty() {
                        <div class="person-results-empty">{ "No one without a baptism record matches." }</div>
                    } else {
                        { for matches.iter().enumerate().map(|(i, c)| {
                            let choose = choose.clone();
                            let picked = c.clone();
                            let is_active = i == active_index;
                            html! {
                                <button
                                    type="button"
                                    id={ format!("baptism-person-{}", c.person_id) }
                                    role="option"
                                    aria-selected={ is_active.to_string() }
                                    tabindex="-1"
                                    class={ classes!("assignments-list-item", "person-option", is_active.then_some("assignments-list-item--selected")) }
                                    onclick={ Callback::from(move |_: MouseEvent| choose.emit(picked.clone())) }
                                >
                                    <span class="person-option-text">
                                        <span class="person-option-name">{ c.name() }</span>
                                        <span class="person-option-meta">
                                            { format!("Family {} · {}", c.family_id, role_label(&c.role)) }
                                        </span>
                                    </span>
                                </button>
                            }
                        }) }
                    }
                </div>
            </>
        }
    };

    let member_picker = chosen.as_ref().map_or_else(search_view, chosen_view);

    html! {
        <aside class="works-form-card">
            <div class="works-form-header">
                <span class="works-form-header-icon">
                    <Plus />
                </span>
                <h3 class="works-form-title">{ "Add Baptism" }</h3>
            </div>

            <div class="works-form-body">
                if let Some(err) = (*form_error).as_deref() {
                    <div class="works-form-error">
                        <svg xmlns="http://www.w3.org/2000/svg" width="13" height="13"
                            viewBox="0 0 24 24" fill="none" stroke="currentColor"
                            stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
                            <circle cx="12" cy="12" r="10"/>
                            <line x1="12" y1="8" x2="12" y2="12"/>
                            <line x1="12" y1="16" x2="12.01" y2="16"/>
                        </svg>
                        { err }
                    </div>
                }

                <div class="member-form-section-label member-form-full">{ "Who was baptized" }</div>

                <div class="settings-theme-picker baptism-who" role="group" aria-label="Who was baptized">
                    <button
                        type="button"
                        class={ classes!("theme-option", (*who == Who::Member).then_some("theme-option--active")) }
                        aria-pressed={ (*who == Who::Member).to_string() }
                        onclick={ set_who(Who::Member) }
                    >
                        { "Member" }
                    </button>
                    <button
                        type="button"
                        class={ classes!("theme-option", (*who == Who::NotMember).then_some("theme-option--active")) }
                        aria-pressed={ (*who == Who::NotMember).to_string() }
                        onclick={ set_who(Who::NotMember) }
                    >
                        { "Non-member" }
                    </button>
                </div>

                if *who == Who::Member {
                    { member_picker }
                } else {
                    <div class="form">
                        <input
                            type="text"
                            id="baptism-first-name"
                            name="first_name"
                            autoComplete="off"
                            class="form-input"
                            placeholder=" "
                            value={ new_baptism.first_name.clone() }
                            oninput={ handle_baptism_change.clone() }
                        />
                        <label for="baptism-first-name" class="form-label">
                            {"First Name"}
                        </label>
                    </div>

                    <div class="form">
                        <input
                            type="text"
                            id="baptism-last-name"
                            name="last_name"
                            autoComplete="off"
                            class="form-input"
                            placeholder=" "
                            value={ new_baptism.last_name.clone() }
                            oninput={ handle_baptism_change.clone() }
                        />
                        <label for="baptism-last-name" class="form-label">
                            {"Last Name"}
                        </label>
                    </div>
                }

                <div class="member-form-section-label member-form-full">{ "Details" }</div>

                <div class="form">
                    <input
                        type="text"
                        id="baptism-date"
                        name="date_baptized"
                        class="form-input"
                        placeholder="YYYY-MM-DD"
                        maxlength="10"
                        inputmode="numeric"
                        value={ new_baptism.date_baptized.clone() }
                        oninput={ on_change_date_baptized }
                    />
                    <label for="baptism-date" class="form-label">
                        {"Date"}
                    </label>
                </div>

                <div class="form">
                    <input
                        type="text"
                        id="baptism-witness"
                        name="witness"
                        class="form-input"
                        placeholder=" "
                        value={ new_baptism.witness.clone()}
                        oninput={ handle_baptism_change.clone() }
                    />
                    <label for="baptism-witness" class="form-label">
                        {"Witness"}
                    </label>
                </div>

                <div class="form">
                    <input
                        type="text"
                        id="baptism-location"
                        name="location"
                        class="form-input"
                        placeholder=" "
                        value={ new_baptism.location.clone() }
                        oninput={ handle_baptism_change.clone() }
                    />
                    <label for="baptism-location" class="form-label">
                        {"Location"}
                    </label>
                </div>
            </div>

            <div class="works-form-footer">
                <button
                    class="btn btn-primary works-form-submit"
                    onclick={ handle_submit }
                    disabled={ to_submit.is_none() }
                >
                    { "Add Baptism" }
                </button>
            </div>
        </aside>
    }
}
