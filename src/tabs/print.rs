//! Print tab: pick a report, set its options, open a print preview.
//!
//! The report itself is built by the backend (`print_report`); this screen
//! only edits a [`ReportRequest`] for each report type and sends it.

use serde::Serialize;
use serde_wasm_bindgen::{from_value, to_value};
use wasm_bindgen_futures::spawn_local;
use web_sys::{HtmlInputElement, HtmlSelectElement};
use yew::prelude::*;

use crate::utils::{fetch_records, invoke};
use models::{Category, MONTH_NAMES, PeopleFilter, PrintOutcome, ReportKind, ReportRequest, Work};

// ─────────────────────────────────────────────────────────────
// Editing a request. Each setter only touches reports that have that
// option, so one control can serve several report types.
// ─────────────────────────────────────────────────────────────

const fn set_month(req: &mut ReportRequest, value: Option<u32>) {
    if let ReportRequest::Birthdays { month, .. } | ReportRequest::Anniversaries { month, .. } = req
    {
        *month = value;
    }
}

const fn set_filter(req: &mut ReportRequest, value: PeopleFilter) {
    if let ReportRequest::Birthdays { filter, .. }
    | ReportRequest::Anniversaries { filter, .. }
    | ReportRequest::Directory { filter, .. }
    | ReportRequest::BulletinEmails { filter } = req
    {
        *filter = value;
    }
}

const fn set_include_children(req: &mut ReportRequest, value: bool) {
    if let ReportRequest::Birthdays {
        include_children, ..
    }
    | ReportRequest::Directory {
        include_children, ..
    } = req
    {
        *include_children = value;
    }
}

const fn set_year(req: &mut ReportRequest, value: Option<i32>) {
    if let ReportRequest::Deaths { year } | ReportRequest::Baptisms { year } = req {
        *year = value;
    }
}

const fn set_category(req: &mut ReportRequest, value: Option<i64>) {
    if let ReportRequest::WorkSignups {
        category_id,
        work_id,
        ..
    } = req
    {
        *category_id = value;
        // A work from another category would make the report empty.
        *work_id = None;
    }
}

const fn set_work(req: &mut ReportRequest, value: Option<i64>) {
    if let ReportRequest::WorkSignups { work_id, .. } = req {
        *work_id = value;
    }
}

const fn set_include_empty(req: &mut ReportRequest, value: bool) {
    if let ReportRequest::WorkSignups { include_empty, .. } = req {
        *include_empty = value;
    }
}

const fn set_blank_lines(req: &mut ReportRequest, value: u32) {
    if let ReportRequest::WorkSignups { blank_lines, .. } = req {
        *blank_lines = value;
    }
}

/// Current month (1–12) and year from the system clock.
fn today() -> (u32, i32) {
    let now = js_sys::Date::new_0();
    let month = now.get_month().saturating_add(1);
    let year = i32::try_from(now.get_full_year()).unwrap_or(2026);
    (month, year)
}

#[derive(Clone, PartialEq)]
enum Status {
    Idle,
    Working,
    Opened(usize),
    Empty,
    Failed(String),
}

async fn send(request: ReportRequest) -> Result<PrintOutcome, String> {
    #[derive(Serialize)]
    struct Args {
        request: ReportRequest,
    }
    let args = to_value(&Args { request }).map_err(|e| e.to_string())?;
    let value = invoke("print_report", args)
        .await
        .map_err(|e| e.as_string().unwrap_or_else(|| "Unknown error".to_string()))?;
    from_value::<PrintOutcome>(value).map_err(|e| e.to_string())
}

// ─────────────────────────────────────────────────────────────
// Small building blocks
// ─────────────────────────────────────────────────────────────

#[derive(Properties, PartialEq)]
struct OptionRowProps {
    label: AttrValue,
    #[prop_or_default]
    description: Option<AttrValue>,
    /// id of the control, so the label is announced with it.
    control_id: AttrValue,
    children: Html,
}

#[function_component(OptionRow)]
fn option_row(props: &OptionRowProps) -> Html {
    html! {
        <div class="settings-row">
            <div class="settings-row-label">
                <label class="settings-label" for={ props.control_id.clone() }>{ &props.label }</label>
                if let Some(desc) = &props.description {
                    <span class="settings-description">{ desc }</span>
                }
            </div>
            <div class="settings-row-control">{ props.children.clone() }</div>
        </div>
    }
}

#[derive(Properties, PartialEq)]
struct ToggleProps {
    id: AttrValue,
    checked: bool,
    on_change: Callback<bool>,
}

#[function_component(Toggle)]
fn toggle(props: &ToggleProps) -> Html {
    let on_change = props.on_change.clone();
    html! {
        <label class="settings-toggle">
            <input
                id={ props.id.clone() }
                type="checkbox"
                class="settings-toggle-input"
                checked={ props.checked }
                onchange={ Callback::from(move |e: Event| {
                    if let Some(input) = e.target_dyn_into::<HtmlInputElement>() {
                        on_change.emit(input.checked());
                    }
                }) }
            />
            <span class="settings-toggle-track"><span class="settings-toggle-thumb" /></span>
        </label>
    }
}

fn select_value(e: &Event) -> Option<String> {
    e.target_dyn_into::<HtmlSelectElement>().map(|s| s.value())
}

fn input_value(e: &Event) -> Option<String> {
    e.target_dyn_into::<HtmlInputElement>().map(|i| i.value())
}

// ─────────────────────────────────────────────────────────────
// The tab
// ─────────────────────────────────────────────────────────────

#[function_component(PrintTab)]
#[allow(clippy::too_many_lines)]
pub fn print_tab() -> Html {
    let (this_month, this_year) = today();
    let selected = use_state(|| ReportKind::Birthdays);
    let requests = use_state(move || {
        ReportKind::ALL
            .iter()
            .map(|k| k.default_request(this_month, this_year))
            .collect::<Vec<_>>()
    });
    let status = use_state(|| Status::Idle);
    let works = use_state(Vec::<Work>::new);
    let categories = use_state(Vec::<Category>::new);

    // Works and categories for the sign-up report's pickers.
    {
        let works = works.clone();
        let categories = categories.clone();
        use_effect_with((), move |()| {
            spawn_local(async move {
                if let Ok(list) = fetch_records::<Work>("get_works").await {
                    works.set(list);
                }
                if let Ok(list) = fetch_records::<Category>("get_categories").await {
                    categories.set(list);
                }
            });
        });
    }

    let kind = *selected;
    let request = requests
        .iter()
        .find(|r| r.kind() == kind)
        .cloned()
        .unwrap_or_else(|| kind.default_request(this_month, this_year));

    // Applies an edit to the selected report's request.
    let edit = {
        let status = status.clone();
        Callback::from(move |f: Box<dyn Fn(&mut ReportRequest)>| {
            let mut next = (*requests).clone();
            if let Some(r) = next.iter_mut().find(|r| r.kind() == kind) {
                f(r);
            }
            requests.set(next);
            status.set(Status::Idle);
        })
    };

    let on_print = {
        let status = status.clone();
        let request = request.clone();
        Callback::from(move |_: MouseEvent| {
            let status = status.clone();
            let request = request.clone();
            status.set(Status::Working);
            spawn_local(async move {
                status.set(match send(request).await {
                    Ok(PrintOutcome::Opened { rows }) => Status::Opened(rows),
                    Ok(PrintOutcome::Empty) => Status::Empty,
                    Err(e) => Status::Failed(e),
                });
            });
        })
    };

    // ── Controls ──

    let month_row = |month: Option<u32>| {
        let edit = edit.clone();
        html! {
            <OptionRow label="Month" control_id="print-month">
                <select
                    id="print-month"
                    class="input form-select print-select"
                    onchange={ Callback::from(move |e: Event| {
                        let value = select_value(&e).and_then(|v| v.parse::<u32>().ok());
                        edit.emit(Box::new(move |r| set_month(r, value)));
                    }) }
                >
                    <option value="" selected={ month.is_none() }>{ "Whole year" }</option>
                    { for MONTH_NAMES.iter().zip(1_u32..).map(|(name, n)| html! {
                        <option value={ n.to_string() } selected={ month == Some(n) }>{ *name }</option>
                    }) }
                </select>
            </OptionRow>
        }
    };

    let filter_row = |filter: PeopleFilter| {
        html! {
            <OptionRow
                label="Include"
                description="Based on each person's Member and Active boxes"
                control_id="print-filter"
            >
                <div class="settings-theme-picker" id="print-filter" role="group" aria-label="Include">
                    { for PeopleFilter::ALL.iter().map(|&option| {
                        let edit = edit.clone();
                        let active = option == filter;
                        html! {
                            <button
                                type="button"
                                class={ classes!("theme-option", active.then_some("theme-option--active")) }
                                aria-pressed={ active.to_string() }
                                onclick={ Callback::from(move |_: MouseEvent| {
                                    edit.emit(Box::new(move |r| set_filter(r, option)));
                                }) }
                            >
                                { option.label() }
                            </button>
                        }
                    }) }
                </div>
            </OptionRow>
        }
    };

    let children_row = |include: bool| {
        let edit = edit.clone();
        html! {
            <OptionRow label="Include children" control_id="print-children">
                <Toggle
                    id="print-children"
                    checked={ include }
                    on_change={ Callback::from(move |v: bool| {
                        edit.emit(Box::new(move |r| set_include_children(r, v)));
                    }) }
                />
            </OptionRow>
        }
    };

    let year_row = |year: Option<i32>| {
        let edit = edit.clone();
        html! {
            <OptionRow
                label="Year"
                description="Leave blank to include every year"
                control_id="print-year"
            >
                <input
                    id="print-year"
                    type="number"
                    class="settings-number-input"
                    min="1800"
                    max="2200"
                    placeholder="All"
                    value={ year.map_or_default(|y| y.to_string()) }
                    onchange={ Callback::from(move |e: Event| {
                        let value = input_value(&e).and_then(|v| v.trim().parse::<i32>().ok());
                        edit.emit(Box::new(move |r| set_year(r, value)));
                    }) }
                />
            </OptionRow>
        }
    };

    let signup_rows = |category_id: Option<i64>,
                       work_id: Option<i64>,
                       include_empty: bool,
                       blank_lines: u32| {
        let on_category = {
            let edit = edit.clone();
            Callback::from(move |e: Event| {
                let value = select_value(&e).and_then(|v| v.parse::<i64>().ok());
                edit.emit(Box::new(move |r| set_category(r, value)));
            })
        };
        let on_work = {
            let edit = edit.clone();
            Callback::from(move |e: Event| {
                let value = select_value(&e).and_then(|v| v.parse::<i64>().ok());
                edit.emit(Box::new(move |r| set_work(r, value)));
            })
        };
        let on_empty = {
            let edit = edit.clone();
            Callback::from(move |v: bool| edit.emit(Box::new(move |r| set_include_empty(r, v))))
        };
        let on_blank = {
            let edit = edit.clone();
            Callback::from(move |e: Event| {
                let value = input_value(&e)
                    .and_then(|v| v.trim().parse::<u32>().ok())
                    .unwrap_or(0)
                    .min(50);
                edit.emit(Box::new(move |r| set_blank_lines(r, value)));
            })
        };
        let works_in_category = works
            .iter()
            .filter(|w| category_id.is_none_or(|c| w.category_id == c))
            .collect::<Vec<_>>();

        html! {
            <>
                <OptionRow label="Category" control_id="print-category">
                    <select id="print-category" class="input form-select print-select" onchange={ on_category }>
                        <option value="" selected={ category_id.is_none() }>{ "All categories" }</option>
                        { for categories.iter().map(|c| html! {
                            <option value={ c.id.to_string() } selected={ category_id == Some(c.id) }>
                                { &c.name }
                            </option>
                        }) }
                    </select>
                </OptionRow>
                <OptionRow label="Work item" control_id="print-work">
                    <select id="print-work" class="input form-select print-select" onchange={ on_work }>
                        <option value="" selected={ work_id.is_none() }>{ "All work items" }</option>
                        { for works_in_category.iter().map(|w| html! {
                            <option value={ w.id.to_string() } selected={ work_id == Some(w.id) }>
                                { &w.description }
                            </option>
                        }) }
                    </select>
                </OptionRow>
                <OptionRow
                    label="Show work items with no sign-ups"
                    control_id="print-include-empty"
                >
                    <Toggle id="print-include-empty" checked={ include_empty } on_change={ on_empty } />
                </OptionRow>
                <OptionRow
                    label="Blank lines"
                    description="Empty rows under each work item for people to write their name in"
                    control_id="print-blank-lines"
                >
                    <input
                        id="print-blank-lines"
                        type="number"
                        class="settings-number-input"
                        min="0"
                        max="50"
                        value={ blank_lines.to_string() }
                        onchange={ on_blank }
                    />
                    <span class="settings-unit">{ "lines" }</span>
                </OptionRow>
            </>
        }
    };

    let options = match request {
        ReportRequest::Birthdays {
            month,
            filter,
            include_children,
        } => {
            html! { <>{ month_row(month) }{ filter_row(filter) }{ children_row(include_children) }</> }
        }
        ReportRequest::Anniversaries { month, filter } => {
            html! { <>{ month_row(month) }{ filter_row(filter) }</> }
        }
        ReportRequest::WorkSignups {
            category_id,
            work_id,
            include_empty,
            blank_lines,
        } => signup_rows(category_id, work_id, include_empty, blank_lines),
        ReportRequest::Directory {
            filter,
            include_children,
        } => html! { <>{ filter_row(filter) }{ children_row(include_children) }</> },
        ReportRequest::BulletinEmails { filter } => filter_row(filter),
        ReportRequest::Deaths { year } | ReportRequest::Baptisms { year } => year_row(year),
    };

    let status_view = match &*status {
        Status::Idle | Status::Working => html! {},
        Status::Opened(rows) => html! {
            <div class="settings-banner settings-banner--success" role="status">
                { format!(
                    "Opened in your browser with {rows} {}. Use Print there, or choose “Save as PDF”.",
                    if *rows == 1 { "entry" } else { "entries" }
                ) }
            </div>
        },
        Status::Empty => html! {
            <div class="settings-banner settings-banner--warning" role="status">
                { "Nothing matches these options, so there is nothing to print." }
            </div>
        },
        Status::Failed(e) => html! {
            <div class="settings-banner settings-banner--error" role="alert">{ e }</div>
        },
    };

    let working = *status == Status::Working;

    html! {
        <div class="print-root">
            <div class="print-layout">
                <nav class="card print-picker" aria-label="Reports">
                    <div class="works-table-toolbar">
                        <h3 class="works-table-title">{ "Reports" }</h3>
                    </div>
                    <div class="assignments-list">
                        { for ReportKind::ALL.iter().map(|&k| {
                            let is_selected = k == kind;
                            let selected = selected.clone();
                            let status = status.clone();
                            html! {
                                <button
                                    type="button"
                                    class={ classes!(
                                        "assignments-list-item",
                                        "print-report-item",
                                        is_selected.then_some("assignments-list-item--selected"),
                                    ) }
                                    aria-current={ is_selected.then_some("true") }
                                    onclick={ Callback::from(move |_: MouseEvent| {
                                        selected.set(k);
                                        status.set(Status::Idle);
                                    }) }
                                >
                                    <span class="print-report-name">{ k.title() }</span>
                                </button>
                            }
                        }) }
                    </div>
                </nav>

                <section class="settings-group print-options" aria-labelledby="print-title">
                    <div class="settings-group-header">
                        <h3 class="settings-group-title" id="print-title">{ kind.title() }</h3>
                    </div>
                    <p class="print-description">{ kind.description() }</p>
                    <div class="settings-rows">{ options }</div>
                    <div class="print-footer">
                        { status_view }
                        <button
                            type="button"
                            class="btn btn-primary"
                            onclick={ on_print }
                            disabled={ working }
                        >
                            { if working { "Preparing…" } else { "Open print preview" } }
                        </button>
                    </div>
                </section>
            </div>
        </div>
    }
}
