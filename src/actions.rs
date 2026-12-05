#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Members,
    Works,
    Assignments,
    Baptisms,
    Deaths,
    Print,
    Import,
    TableList,
    Backup,
    Settings,
    About,
    Exit,
}

impl Action {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Members => "Members",
            Self::Works => "Works",
            Self::Assignments => "Assignments",
            Self::Baptisms => "Baptisms",
            Self::Deaths => "Deaths",
            Self::Print => "Print reports",
            Self::Import => "Import data",
            Self::TableList => "Table list",
            Self::Backup => "Perform backup",
            Self::Settings => "Settings",
            Self::About => "About Eusebius",
            Self::Exit => "Exit",
        }
    }

    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Members => "update-members",
            Self::Works => "update-works",
            Self::Assignments => "update-assignments",
            Self::Baptisms => "update-baptisms",
            Self::Deaths => "update-deaths",
            Self::Print => "print-reports",
            Self::Import => "import-alpha5",
            Self::TableList => "view-tables",
            Self::Backup => "perform-backup",
            Self::Settings => "settings",
            Self::About => "about",
            Self::Exit => "exit",
        }
    }

    #[must_use]
    pub const fn shortcut_key(self) -> Option<&'static str> {
        match self {
            Self::Members => Some("1"),
            Self::Works => Some("2"),
            Self::Assignments => Some("3"),
            Self::Baptisms => Some("4"),
            Self::Deaths => Some("5"),
            Self::Print => Some("p"),
            Self::Import => Some("i"),
            Self::TableList => Some("t"),
            Self::Backup => Some("b"),
            Self::Settings => Some(","),
            Self::About | Self::Exit => None,
        }
    }

    #[must_use]
    pub fn shortcut_label(self) -> Option<String> {
        self.shortcut_key()
            .map(|k| format!("Ctrl {}", k.to_uppercase()))
    }

    const fn keywords(self) -> &'static str {
        match self {
            Self::Members => "people update edit",
            Self::Works | Self::Baptisms | Self::Deaths => "update edit",
            Self::Assignments => "update edit roles",
            Self::Print => {
                "print report pdf birthdays anniversaries directory sign-up signup email deaths baptisms"
            }
            Self::Import => "import alpha migrate asc csv members load",
            Self::TableList => "tables database browse",
            Self::Backup => "save export copy",
            Self::Settings => "preferences options",
            Self::About => "version info",
            Self::Exit => "quit close",
        }
    }

    #[must_use]
    pub fn matches(self, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return true;
        }
        let hay = format!("{} {}", self.label(), self.keywords()).to_lowercase();
        q.split_whitespace().all(|word| hay.contains(word))
    }

    #[must_use]
    pub fn from_shortcut(key: &str) -> Option<Self> {
        let key = key.to_lowercase();
        ALL.iter()
            .copied()
            .find(|a| a.shortcut_key() == Some(key.as_str()))
    }
}

const ALL: [Action; 12] = [
    Action::Members,
    Action::Works,
    Action::Assignments,
    Action::Baptisms,
    Action::Deaths,
    Action::Print,
    Action::Import,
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
        actions: &[
            Action::Print,
            Action::Import,
            Action::TableList,
            Action::Backup,
        ],
    },
];

pub const SEARCH_ONLY: Group = Group {
    label: "App",
    actions: &[Action::Settings, Action::About, Action::Exit],
};
