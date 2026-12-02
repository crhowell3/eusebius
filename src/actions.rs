#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Members,
    Works,
    Assignments,
    Baptisms,
    Deaths,
    TableList,
    Backup,
    Settings,
    About,
    Exit,
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Action::Members => "Members",
            Action::Works => "Works",
            Action::Assignments => "Assignments",
            Action::Baptisms => "Baptisms",
            Action::Deaths => "Deaths",
            Action::TableList => "Table list",
            Action::Backup => "Perform backup",
            Action::Settings => "Settings",
            Action::About => "About Eusebius",
            Action::Exit => "Exit",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Action::Members => "update-members",
            Action::Works => "update-works",
            Action::Assignments => "update-assignments",
            Action::Baptisms => "update-baptisms",
            Action::Deaths => "update-deaths",
            Action::TableList => "view-tables",
            Action::Backup => "perform-backup",
            Action::Settings => "settings",
            Action::About => "about",
            Action::Exit => "exit",
        }
    }

    pub fn shortcut_key(self) -> Option<&'static str> {
        match self {
            Action::Members => Some("1"),
            Action::Works => Some("2"),
            Action::Assignments => Some("3"),
            Action::Baptisms => Some("4"),
            Action::Deaths => Some("5"),
            Action::TableList => Some("t"),
            Action::Backup => Some("b"),
            Action::Settings => Some(","),
            Action::About | Action::Exit => None,
        }
    }

    pub fn shortcut_label(self) -> Option<String> {
        self.shortcut_key()
            .map(|k| format!("Ctrl {}", k.to_uppercase()))
    }

    fn keywords(self) -> &'static str {
        match self {
            Action::Members => "people update edit",
            Action::Works => "update edit",
            Action::Assignments => "update edit roles",
            Action::Baptisms => "update edit",
            Action::Deaths => "update edit",
            Action::TableList => "tables database browse",
            Action::Backup => "save export copy",
            Action::Settings => "preferences options",
            Action::About => "version info",
            Action::Exit => "quit close",
        }
    }

    pub fn matches(self, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return true;
        }
        let hay = format!("{} {}", self.label(), self.keywords()).to_lowercase();
        q.split_whitespace().all(|word| hay.contains(word))
    }

    pub fn from_shortcut(key: &str) -> Option<Action> {
        let key = key.to_lowercase();
        ALL.iter()
            .copied()
            .find(|a| a.shortcut_key() == Some(key.as_str()))
    }
}

const ALL: [Action; 10] = [
    Action::Members,
    Action::Works,
    Action::Assignments,
    Action::Baptisms,
    Action::Deaths,
    Action::TableList,
    Action::Backup,
    Action::Settings,
    Action::About,
    Action::Exit,
];

pub struct Group {
    pub label: &'static str,
    pub actions: &'static [Action],
}

pub const GROUPS: &[Group] = &[
    Group {
        label: "Update records",
        actions: &[
            Action::Members,
            Action::Works,
            Action::Assignments,
            Action::Baptisms,
            Action::Deaths,
        ],
    },
    Group {
        label: "Data",
        actions: &[Action::TableList, Action::Backup],
    },
];

pub const SEARCH_ONLY: Group = Group {
    label: "App",
    actions: &[Action::Settings, Action::About, Action::Exit],
};
