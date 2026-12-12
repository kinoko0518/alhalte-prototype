//! Scene metro DAG layout (`hotesse`).

use std::collections::BTreeMap;

use alhalte_core::ManifestId;
use serde::{Deserialize, Serialize};

/// Input scene metadata used to compute the chronological metro DAG.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneInput {
    /// Scene manifest identifier.
    pub manifest_id: ManifestId,
    /// Human-readable scene title.
    pub name: String,
    /// Parent scene manifest IDs from which this scene branched or merged.
    pub parents: Vec<ManifestId>,
    /// UNIX timestamp (seconds) of the first message in this scene.
    pub first_message_timestamp: i64,
}

/// Positioned node in a computed scene metro graph.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetroNode {
    /// Scene manifest identifier.
    pub manifest_id: ManifestId,
    /// Human-readable scene title.
    pub name: String,
    /// Parent scene manifest IDs.
    pub parents: Vec<ManifestId>,
    /// UNIX timestamp (seconds) of the first message in this scene.
    pub first_message_timestamp: i64,
    /// Zero-based chronological row index.
    pub row: usize,
    /// Zero-based horizontal git-log lane index.
    pub lane: usize,
}

/// Directed edge connecting a parent scene node to a child scene node.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetroEdge {
    /// Parent scene manifest ID.
    pub from: ManifestId,
    /// Child scene manifest ID.
    pub to: ManifestId,
    /// Lane assigned to the parent node.
    pub from_lane: usize,
    /// Lane assigned to the child node.
    pub to_lane: usize,
}

/// Computed git-log style scene metro DAG.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetroGraph {
    /// Total number of lanes used across the graph.
    pub lane_count: usize,
    /// Chronologically ordered nodes with `(row, lane)` coordinates.
    pub nodes: Vec<MetroNode>,
    /// Directed parent-to-child edges with lane coordinates.
    pub edges: Vec<MetroEdge>,
}

impl MetroGraph {
    /// Serializes this metro graph into `metrograph.toml` format.
    #[must_use]
    pub fn to_toml(&self) -> String {
        toml::to_string(self).unwrap_or_default()
    }
}

/// Builds a git-log style [`MetroGraph`] from `scenes`.
///
/// Scenes are sorted chronologically by `(first_message_timestamp, manifest_id)`.
/// Each scene continues the lane of its earliest active parent tip if available, or allocates
/// the lowest free lane when branching or starting a new root. Merged secondary parent lanes
/// are released for reuse.
#[must_use]
pub fn build_metro_graph(scenes: &[SceneInput]) -> MetroGraph {
    let mut sorted: Vec<&SceneInput> = scenes.iter().collect();
    sorted.sort_by_key(|s| (s.first_message_timestamp, s.manifest_id));

    let mut lane_tips: Vec<Option<ManifestId>> = Vec::new();
    let mut node_lanes: BTreeMap<ManifestId, usize> = BTreeMap::new();
    let mut nodes: Vec<MetroNode> = Vec::with_capacity(sorted.len());
    let mut edges: Vec<MetroEdge> = Vec::new();

    for (row, scene) in sorted.into_iter().enumerate() {
        // Find the smallest lane whose current tip is one of `scene.parents`.
        let mut chosen_lane: Option<usize> = None;
        for (idx, tip) in lane_tips.iter().enumerate() {
            if let Some(tip_id) = tip
                && scene.parents.contains(tip_id)
            {
                chosen_lane = Some(idx);
                break;
            }
        }

        let lane = match chosen_lane {
            Some(l) => l,
            None => match lane_tips.iter().position(Option::is_none) {
                Some(free) => free,
                None => {
                    lane_tips.push(None);
                    lane_tips.len() - 1
                }
            },
        };

        // Release any other active parent lanes that merge into this node.
        for (idx, tip) in lane_tips.iter_mut().enumerate() {
            if idx != lane
                && let Some(tip_id) = tip
                && scene.parents.contains(tip_id)
            {
                *tip = None;
            }
        }

        lane_tips[lane] = Some(scene.manifest_id);
        node_lanes.insert(scene.manifest_id, lane);

        for parent_id in &scene.parents {
            if let Some(&from_lane) = node_lanes.get(parent_id) {
                edges.push(MetroEdge {
                    from: *parent_id,
                    to: scene.manifest_id,
                    from_lane,
                    to_lane: lane,
                });
            }
        }

        nodes.push(MetroNode {
            manifest_id: scene.manifest_id,
            name: scene.name.clone(),
            parents: scene.parents.clone(),
            first_message_timestamp: scene.first_message_timestamp,
            row,
            lane,
        });
    }

    MetroGraph {
        lane_count: lane_tips.len(),
        nodes,
        edges,
    }
}
