//! Selection reads the same authored site and row keys as lookup (LLP 1172.020 E7).
use exact_engine_api::{Mounted, Site};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    TestId(String),
    Node(u32),
    Point([f64; 2]),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Mount {
    pub site: u64,
    pub keys: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Query {
    Select(Target),
    Deselect,
    Current,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Candidate {
    Target(Target),
    Site(Mount),
}

/// The candidate as found in one presented revision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub node: Mounted,
    pub file: String,
    pub site: Site,
    pub source_revision: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Absence {
    Unselected,
    NotMounted,
    Ambiguous,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub file: String,
    pub start: u32,
    pub end: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selected {
    pub node: Mounted,
    pub place: Place,
    pub source_revision: String,
    pub presented_revision: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Selection {
    Mounted(Selected),
    Absent { reason: Absence },
}

impl std::fmt::Display for Mount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "site {} [{}]", self.site, self.keys.join(", "))
    }
}

impl Candidate {
    pub fn matches(&self, node: &Mounted) -> bool {
        match self {
            Self::Target(Target::TestId(id)) => node.test_id.as_ref() == Some(id),
            Self::Target(Target::Node(number)) => node.node == Some(*number),
            Self::Target(Target::Point(_)) => false,
            Self::Site(mount) => node.site == mount.site && node.keys.as_ref() == Some(&mount.keys),
        }
    }
}

impl Query {
    pub fn candidate(&self, selected: Option<&Mount>) -> Option<Candidate> {
        match self {
            Self::Select(target) => Some(Candidate::Target(target.clone())),
            Self::Current => selected.cloned().map(Candidate::Site),
            Self::Deselect => None,
        }
    }

    /// The journal receives a change only after the carrier has answered.
    pub fn change(&self, selection: &Selection, current: Option<&Mount>) -> Option<Option<Mount>> {
        let change = match (self, selection) {
            (Self::Select(_), Selection::Mounted(selected)) => Some(Some(Mount {
                site: selected.node.site,
                keys: selected
                    .node
                    .keys
                    .clone()
                    .expect("a selected node has row keys"),
            })),
            (Self::Deselect, _) => Some(None),
            _ => None,
        }?;
        (change.as_ref() != current).then_some(change)
    }
}

impl Selection {
    pub fn from_read(
        found: Result<Found, Absence>,
        presented_revision: u64,
    ) -> Result<Self, String> {
        match found {
            Ok(Found {
                node,
                file,
                site,
                source_revision,
            }) => {
                if node.node.is_none() || node.keys.is_none() {
                    return Err(
                        "the node has no mounted identity; rebuild with development sites".into(),
                    );
                }
                Ok(Self::Mounted(Selected {
                    node,
                    place: Place {
                        file,
                        start: site.source.start,
                        end: site.source.end,
                    },
                    source_revision,
                    presented_revision,
                }))
            }
            Err(reason) => Ok(Self::Absent { reason }),
        }
    }

    pub fn unselected() -> Self {
        Self::Absent {
            reason: Absence::Unselected,
        }
    }
}
