import { buildMetroGraph, type MetroEdge, type MetroGraph, type MetroNode } from './orfevre';
import type { SceneView } from './types';

export const METRO_ROW_HEIGHT = 40;
export const METRO_LANE_STEP = 28;
export const METRO_GRAPH_PAD_X = 18;

export const METRO_LANE_COLORS = [
  'var(--np-color-primary)',
  'var(--np-color-tertiary)',
  'var(--np-color-secondary)',
  'var(--np-color-error)',
] as const;

/** Returns the Material You CSS color variable for a metro lane index. */
export function metroLaneColor(lane: number): string {
  const safeLane = Math.max(0, lane);
  return METRO_LANE_COLORS[safeLane % METRO_LANE_COLORS.length];
}

/**
 * Resolves which lane's color an edge should use:
 * - Straight edge (`from_lane === to_lane`): that lane
 * - Branching out (`to_lane > from_lane`): the new branch's lane (`to_lane`)
 * - Merging in (`from_lane > to_lane`): the merging branch's lane (`from_lane`)
 */
export function metroEdgeLane(edge: Pick<MetroEdge, 'from_lane' | 'to_lane'>): number {
  return Math.max(edge.from_lane, edge.to_lane);
}

/**
 * Builds the chronological scene metro DAG using canonical scene order (`idx`),
 * guaranteeing that Lobby (`00000000`) and parent scenes always precede their children
 * regardless of whether a scene has messages yet.
 */
export async function buildSceneMetroGraph(
  scenes: ReadonlyArray<Pick<SceneView, 'manifestId' | 'name' | 'parents'>>,
): Promise<MetroGraph> {
  return buildMetroGraph(
    scenes.map((scene, idx) => ({
      manifest_id: scene.manifestId,
      name: scene.name,
      parents: scene.parents,
      first_message_timestamp: idx,
    })),
  );
}

export interface MetroRenderedNode {
  node: MetroNode;
  cx: number;
  cy: number;
  color: string;
}

export interface MetroRenderedEdge {
  key: string;
  from: string;
  to: string;
  pathD: string;
  color: string;
}

export interface MetroGeometry {
  svgWidth: number;
  svgHeight: number;
  rowHeight: number;
  nodes: MetroRenderedNode[];
  edges: MetroRenderedEdge[];
}

/** Computes shared SVG geometry & lane colors for both live `SceneMetroPopover` and HTML export. */
export function computeMetroGeometry(graph: MetroGraph | null): MetroGeometry {
  const rawNodes = graph?.nodes ?? [];
  const rawEdges = graph?.edges ?? [];
  const nodeById = new Map(rawNodes.map((n) => [n.manifest_id, n]));
  const maxLane = rawNodes.reduce((m, n) => (n.lane > m ? n.lane : m), 0);
  const svgWidth = METRO_GRAPH_PAD_X * 2 + maxLane * METRO_LANE_STEP;
  const svgHeight = Math.max(METRO_ROW_HEIGHT, rawNodes.length * METRO_ROW_HEIGHT);

  const edges: MetroRenderedEdge[] = [];
  for (const edge of rawEdges) {
    const fromNode = nodeById.get(edge.from);
    const toNode = nodeById.get(edge.to);
    if (!fromNode || !toNode) continue;
    const x1 = METRO_GRAPH_PAD_X + edge.from_lane * METRO_LANE_STEP;
    const y1 = fromNode.row * METRO_ROW_HEIGHT + METRO_ROW_HEIGHT / 2;
    const x2 = METRO_GRAPH_PAD_X + edge.to_lane * METRO_LANE_STEP;
    const y2 = toNode.row * METRO_ROW_HEIGHT + METRO_ROW_HEIGHT / 2;
    const midY = (y1 + y2) / 2;
    edges.push({
      key: `${edge.from}-${edge.to}`,
      from: edge.from,
      to: edge.to,
      pathD: `M ${x1} ${y1} C ${x1} ${midY}, ${x2} ${midY}, ${x2} ${y2}`,
      color: metroLaneColor(metroEdgeLane(edge)),
    });
  }

  const nodes: MetroRenderedNode[] = rawNodes.map((node) => ({
    node,
    cx: METRO_GRAPH_PAD_X + node.lane * METRO_LANE_STEP,
    cy: node.row * METRO_ROW_HEIGHT + METRO_ROW_HEIGHT / 2,
    color: metroLaneColor(node.lane),
  }));

  return {
    svgWidth,
    svgHeight,
    rowHeight: METRO_ROW_HEIGHT,
    nodes,
    edges,
  };
}
