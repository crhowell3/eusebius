use serde::{Deserialize, Serialize};

pub mod family_filter;
pub mod import;
pub mod reports;
pub use family_filter::{FamilyFilter, MembershipFilter, StatusFilter, distinct_values};
pub use import::*;
pub use reports::*;

/// UI scale choices offered in Settings, as percentages.
pub const UI_SCALE_OPTIONS: [u32; 6] = [80, 90, 100, 110, 125, 150];
pub const UI_SCALE_DEFAULT: u32 = 100;
pub const UI_SCALE_MIN: u32 = 50;
pub const UI_SCALE_MAX: u32 = 200;

/// Converts a stored percentage into the zoom factor the webview expects,
/// clamped to a sane range in case settings.toml was edited by hand.
#[must_use]
pub fn ui_scale_factor(percent: u32) -> f64 {
    f64::from(percent.clamp(UI_SCALE_MIN, UI_SCALE_MAX)) / 100.0
}

// `serde(default)` lets settings files written by older versions (which
// lack newer fields such as `ui_scale`) still load, filling the gaps from
// `Default`. Unknown keys from older versions (e.g. `font_size`) are ignored.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub theme: String,
    /// Whole-interface zoom, in percent (100 = normal size).
    pub ui_scale: u32,
    pub confirm_before_delete: bool,
    pub rows_per_page: u32,
    pub max_backups: u32,
    pub backup_on_startup: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: "system".to_string(),
            ui_scale: UI_SCALE_DEFAULT,
            confirm_before_delete: true,
            rows_per_page: 50,
            max_backups: 10,
            backup_on_startup: false,
        }
    }
}

pub enum GenericAction {
    SetField { name: String, value: String },
    SetBool { name: String, value: bool },
    Reset,
}

pub enum SpouseAction {
    SetField { name: String, value: String },
    SetBool { name: String, value: bool },
    Reset,
    Load(Spouse),
}

#[derive(Deserialize, Serialize, Clone, PartialEq)]
pub struct TableInfo {
    pub name: String,
    pub path: String,
}

#[derive(Default, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(sqlx::FromRow))]
pub struct Work {
    pub id: i64,
    pub description: String,
    pub category_id: i64,
    pub category_tag: String,
    pub category_name: String,
}

impl yew::prelude::Reducible for Work {
    type Action = GenericAction;

    fn reduce(self: std::rc::Rc<Self>, action: Self::Action) -> std::rc::Rc<Self> {
        match action {
            GenericAction::SetField { name, value } => {
                let mut updated = (*self).clone();
                match name.as_str() {
                    "description" => updated.description = value,
                    "category_id" => {
                        if let Ok(id) = value.parse::<i64>() {
                            updated.category_id = id;
                        }
                    }
                    _ => {}
                }
                std::rc::Rc::new(updated)
            }
            GenericAction::SetBool { name: _, value: _ } => {
                let updated = (*self).clone();
                std::rc::Rc::new(updated)
            }
            GenericAction::Reset => std::rc::Rc::new(Work::default()),
        }
    }
}

fn today_string() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

/// A baptism. Several can belong to one household, and a baptism of
/// someone who isn't a member has no family ID.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(sqlx::FromRow))]
pub struct Baptism {
    /// Assigned by the database; 0 for a baptism not saved yet.
    #[serde(default)]
    pub id: i64,
    /// The baptized person, when they're in Eusebius (a head, spouse or
    /// child). `None` for someone who isn't a member. When set, the
    /// family ID and names come from that person.
    #[serde(default)]
    pub person_id: Option<i64>,
    /// Optional link to a household ("" for none). Kept even when no
    /// household has this ID yet, so it links once that household exists.
    pub family_id: String,
    pub last_name: String,
    pub first_name: String,
    pub date_baptized: String,
    pub witness: String,
    pub location: String,
    /// Name of the linked household's head, when `family_id` matches one.
    /// Filled in by `get_baptisms`; never stored.
    #[serde(default)]
    #[cfg_attr(not(target_arch = "wasm32"), sqlx(default))]
    pub household_name: String,
}

impl Default for Baptism {
    fn default() -> Self {
        Self {
            id: 0,
            person_id: None,
            family_id: String::new(),
            last_name: String::new(),
            first_name: String::new(),
            date_baptized: today_string(),
            witness: String::new(),
            location: String::new(),
            household_name: String::new(),
        }
    }
}

impl yew::prelude::Reducible for Baptism {
    type Action = GenericAction;

    fn reduce(self: std::rc::Rc<Self>, action: Self::Action) -> std::rc::Rc<Self> {
        match action {
            GenericAction::SetField { name, value } => {
                let mut updated = (*self).clone();
                match name.as_str() {
                    "family_id" => updated.family_id = value,
                    "last_name" => updated.last_name = value,
                    "first_name" => updated.first_name = value,
                    "date_baptized" => updated.date_baptized = value,
                    "witness" => updated.witness = value,
                    "location" => updated.location = value,
                    _ => {}
                }
                std::rc::Rc::new(updated)
            }
            GenericAction::SetBool { name: _, value: _ } => {
                let updated = (*self).clone();
                std::rc::Rc::new(updated)
            }
            GenericAction::Reset => std::rc::Rc::new(Baptism::default()),
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Default, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(sqlx::FromRow))]
pub struct Child {
    pub id: i64,
    pub person_id: Option<i64>,
    pub family_id: String,
    pub first_name: String,
    pub last_name: String,
    pub date_of_birth: String,
    pub is_member: bool,
    pub is_active: bool,
    pub cell_phone: String,
    pub work_phone: String,
    pub email_address: String,
    pub on_bulletin_email_list: bool,
}

impl Child {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl yew::prelude::Reducible for Child {
    type Action = GenericAction;

    fn reduce(self: std::rc::Rc<Self>, action: Self::Action) -> std::rc::Rc<Self> {
        match action {
            GenericAction::SetField { name, value } => {
                let mut updated = (*self).clone();
                match name.as_str() {
                    "family_id" => updated.family_id = value,
                    "last_name" => updated.last_name = value,
                    "first_name" => updated.first_name = value,
                    "date_of_birth" => updated.date_of_birth = value,
                    "cell_phone" => updated.cell_phone = value,
                    "work_phone" => updated.work_phone = value,
                    "email_address" => updated.email_address = value,
                    _ => {}
                }
                std::rc::Rc::new(updated)
            }
            GenericAction::SetBool { name, value } => {
                let mut updated = (*self).clone();
                match name.as_str() {
                    "is_member" => updated.is_member = value,
                    "is_active" => updated.is_active = value,
                    "on_bulletin_email_list" => updated.on_bulletin_email_list = value,
                    _ => {}
                }
                std::rc::Rc::new(updated)
            }
            GenericAction::Reset => std::rc::Rc::new(Child::default()),
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[cfg_attr(not(target_arch = "wasm32"), derive(sqlx::FromRow))]
pub struct Spouse {
    pub family_id: String,
    pub first_name: String,
    pub last_name: String,
    pub date_of_birth: String,
    pub is_member: bool,
    pub is_active: bool,
    pub cell_phone: String,
    pub work_phone: String,
    pub email_address: String,
    pub on_bulletin_email_list: bool,
}

impl Spouse {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl yew::prelude::Reducible for Spouse {
    type Action = SpouseAction;

    fn reduce(self: std::rc::Rc<Self>, action: Self::Action) -> std::rc::Rc<Self> {
        match action {
            SpouseAction::SetField { name, value } => {
                let mut updated = (*self).clone();
                match name.as_str() {
                    "family_id" => updated.family_id = value,
                    "last_name" => updated.last_name = value,
                    "first_name" => updated.first_name = value,
                    "date_of_birth" => updated.date_of_birth = value,
                    "cell_phone" => updated.cell_phone = value,
                    "work_phone" => updated.work_phone = value,
                    "email_address" => updated.email_address = value,
                    _ => {}
                }
                std::rc::Rc::new(updated)
            }
            SpouseAction::SetBool { name, value } => {
                let mut updated = (*self).clone();
                match name.as_str() {
                    "is_member" => updated.is_member = value,
                    "is_active" => updated.is_active = value,
                    "on_bulletin_email_list" => updated.on_bulletin_email_list = value,
                    _ => {}
                }
                std::rc::Rc::new(updated)
            }
            SpouseAction::Reset => std::rc::Rc::new(Spouse::default()),
            SpouseAction::Load(existing) => std::rc::Rc::new(existing),
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Default, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(sqlx::FromRow))]
pub struct Family {
    pub family_id: String,
    pub mail_route: String,
    pub last_name: String,
    pub first_name: String,
    pub is_member: bool,
    pub is_active: bool,
    pub date_of_birth: String,
    pub anniversary_month: String,
    pub anniversary_day: String,
    pub home_phone: String,
    pub cell_phone: String,
    pub work_phone: String,
    pub address: String,
    pub city: String,
    pub state: String,
    pub zip: String,
    pub email_address: String,
    pub on_bulletin_email_list: bool,
}

impl Family {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl yew::prelude::Reducible for Family {
    type Action = GenericAction;

    fn reduce(self: std::rc::Rc<Self>, action: Self::Action) -> std::rc::Rc<Self> {
        match action {
            GenericAction::SetField { name, value } => {
                let mut updated = (*self).clone();
                match name.as_str() {
                    "mail_route" => updated.mail_route = value,
                    "last_name" => updated.last_name = value,
                    "first_name" => updated.first_name = value,
                    "date_of_birth" => updated.date_of_birth = value,
                    "anniversary_month" => updated.anniversary_month = value,
                    "anniversary_day" => updated.anniversary_day = value,
                    "home_phone" => updated.home_phone = value,
                    "cell_phone" => updated.cell_phone = value,
                    "work_phone" => updated.work_phone = value,
                    "address" => updated.address = value,
                    "city" => updated.city = value,
                    "state" => updated.state = value,
                    "zip" => updated.zip = value,
                    "email_address" => updated.email_address = value,
                    _ => {}
                }
                std::rc::Rc::new(updated)
            }
            GenericAction::SetBool { name, value } => {
                let mut updated = (*self).clone();
                match name.as_str() {
                    "is_member" => updated.is_member = value,
                    "is_active" => updated.is_active = value,
                    "on_bulletin_email_list" => updated.on_bulletin_email_list = value,
                    _ => {}
                }
                std::rc::Rc::new(updated)
            }
            GenericAction::Reset => std::rc::Rc::new(Family::default()),
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Default, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(sqlx::FromRow))]
pub struct Death {
    pub id: i64,
    pub first_name: String,
    pub last_name: String,
    pub date_of_death: String,
}

impl Death {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl yew::prelude::Reducible for Death {
    type Action = GenericAction;

    fn reduce(self: std::rc::Rc<Self>, action: Self::Action) -> std::rc::Rc<Self> {
        match action {
            GenericAction::SetField { name, value } => {
                let mut updated = (*self).clone();
                match name.as_str() {
                    "last_name" => updated.last_name = value,
                    "first_name" => updated.first_name = value,
                    "date_of_death" => updated.date_of_death = value,
                    _ => {}
                }
                std::rc::Rc::new(updated)
            }
            GenericAction::SetBool { name: _, value: _ } => {
                let updated = (*self).clone();
                std::rc::Rc::new(updated)
            }
            GenericAction::Reset => std::rc::Rc::new(Death::default()),
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Default, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(sqlx::FromRow))]
pub struct Category {
    pub id: i64,
    pub tag: String,
    pub name: String,
}

impl Category {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

pub enum CategoryAction {
    SetName(String),
    SetTag(String),
    Reset,
}

impl yew::prelude::Reducible for Category {
    type Action = CategoryAction;

    fn reduce(self: std::rc::Rc<Self>, action: Self::Action) -> std::rc::Rc<Self> {
        match action {
            CategoryAction::SetName(name) => std::rc::Rc::new(Self {
                id: self.id,
                tag: self.tag.clone(),
                name,
            }),
            CategoryAction::SetTag(tag) => std::rc::Rc::new(Self {
                id: self.id,
                tag,
                name: self.name.clone(),
            }),
            CategoryAction::Reset => std::rc::Rc::new(Category::default()),
        }
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Default)]
#[cfg_attr(not(target_arch = "wasm32"), derive(sqlx::FromRow))]
pub struct Person {
    pub id: i64,
    pub family_id: String,
    pub role: String,
    pub first_name: String,
    pub last_name: String,
}

/// Someone in a household who has no baptism record yet, offered when
/// recording a member's baptism.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[cfg_attr(not(target_arch = "wasm32"), derive(sqlx::FromRow))]
pub struct BaptismCandidate {
    pub person_id: i64,
    pub family_id: String,
    pub first_name: String,
    pub last_name: String,
    /// "head", "spouse" or "child".
    pub role: String,
    /// The head of household's name.
    pub household_name: String,
}

impl BaptismCandidate {
    #[must_use]
    pub fn name(&self) -> String {
        format!("{} {}", self.first_name.trim(), self.last_name.trim())
    }

    /// Whether every word of `query` appears in the name, family ID or
    /// household name (ignoring case).
    #[must_use]
    pub fn matches(&self, query: &str) -> bool {
        let haystack = format!(
            "{} {} {} {}",
            self.first_name, self.last_name, self.family_id, self.household_name
        )
        .to_lowercase();
        query
            .split_whitespace()
            .all(|word| haystack.contains(&word.to_lowercase()))
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Default)]
#[cfg_attr(not(target_arch = "wasm32"), derive(sqlx::FromRow))]
pub struct MemberWorkView {
    pub id: i64,
    pub person_id: i64,
    pub first_name: String,
    pub last_name: String,
    pub role: String,
    pub family_id: String,
    pub work_id: i64,
    pub description: String,
    pub category_name: String,
}
