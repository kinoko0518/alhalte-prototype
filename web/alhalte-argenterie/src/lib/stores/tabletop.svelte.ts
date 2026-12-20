import {
  BINDING_SCENE_TABLETOP,
  PERM_ALL,
  PERM_READ_WRITE,
  SCHEME_TEMPLATE,
  formatAddress64,
  formatManifestId,
  serializeManifestBody,
} from '../roomAuth';
import {
  PANEL_MUTATE_THROTTLE_MS,
  asString,
  buildPanelEntries,
  buildPieceEntries,
  buildTabletopReplaceDiff,
  createThrottle,
  decodeEntriesForMutate,
  extractTabletopDataEntries,
  panelDeleteKeys,
  parseTabletopItems,
  pieceDeleteKeys,
  randomHex8,
} from '../roomParsers';
import type {
  BackdropImage,
  BackgroundImage,
  FieldPanelItem,
  FieldPieceItem,
  SceneView,
  TabletopTemplateView,
  Vec2,
  Vec3,
} from '../types';
import type { RoomSessionStore } from './roomSession.svelte';

export interface TabletopStoreDeps {
  session: RoomSessionStore;
  getScenes: () => SceneView[];
  getActiveScene: () => SceneView | undefined;
  applySceneMaterialYouIfNeeded: (
    scene: { bgi?: BackgroundImage; bg?: BackdropImage } | undefined,
  ) => void;
}

/**
 * Tabletop board & template sub-store: panels, pieces, 200ms drag throttling,
 * and on-demand Lazy Load of tabletop templates.
 */
export function createTabletopStore(deps: TabletopStoreDeps) {
  const { session } = deps;

  const panelThrottleMap = new Map<
    string,
    ReturnType<typeof createThrottle<[Record<string, unknown>, string[]]>>
  >();

  const templates = $derived.by<TabletopTemplateView[]>(() => {
    const list: Array<{ manifestNum: number; view: TabletopTemplateView }> = [];
    for (const m of session.manifests) {
      if (m.scheme !== SCHEME_TEMPLATE) continue;
      const tabletopEntry = m.states.find((s) => s.binding === BINDING_SCENE_TABLETOP);
      const tabletopAddr = tabletopEntry?.addrHex ?? formatAddress64(m.manifestId, 1);
      const ttEntries = session.getStateEntries(tabletopAddr);
      const parsedTt = parseTabletopItems(ttEntries);
      const tplName = asString(ttEntries, 'name')?.trim() || `テンプレート ${m.manifestNum}`;
      list.push({
        manifestNum: m.manifestNum,
        view: {
          manifestId: m.manifestId,
          name: tplName,
          tabletopStateAddr: tabletopAddr,
          panels: parsedTt.panels,
          pieces: parsedTt.pieces,
          bgms: parsedTt.bgms,
          bgi: parsedTt.bgi,
          bg: parsedTt.bg,
          canWrite: session.canWriteState(tabletopAddr),
          canDelete: session.canWriteRoom && session.canOwnManifest(m.manifestId),
        },
      });
    }
    list.sort((a, b) => a.manifestNum - b.manifestNum);
    return list.map((item) => item.view);
  });

  /** Lazily loads all readable tabletop template states (e.g. when opening template UI). */
  async function ensureTemplatesLoaded(): Promise<void> {
    const addrs = templates
      .map((t) => t.tabletopStateAddr)
      .filter((a): a is string => Boolean(a));
    await session.ensureStatesLoaded(addrs, false);
  }

  function flushTabletopThrottles(tabletopAddr: string): void {
    const prefix = `${tabletopAddr}:`;
    for (const [key, throttled] of panelThrottleMap.entries()) {
      if (key.startsWith(prefix)) {
        throttled.flush();
      }
    }
  }

  function cancelTabletopThrottles(tabletopAddr: string): void {
    const prefix = `${tabletopAddr}:`;
    for (const [key, throttled] of [...panelThrottleMap.entries()]) {
      if (key.startsWith(prefix)) {
        throttled.cancel();
        panelThrottleMap.delete(key);
      }
    }
  }

  function dispose(): void {
    for (const throttled of panelThrottleMap.values()) {
      throttled.flush();
    }
    panelThrottleMap.clear();
  }

  async function addPanel(
    sceneManifestId: string,
    panel: Omit<FieldPanelItem, 'id'> & { id?: string },
  ): Promise<string> {
    const scene = deps.getScenes().find((s) => s.manifestId === formatManifestId(sceneManifestId));
    if (!scene) throw new Error(`Scene ${sceneManifestId} not found`);
    const id = panel.id ?? `panel_${Date.now().toString(36)}`;
    await session.mutateState(scene.tabletopStateAddr, buildPanelEntries(id, panel));
    return id;
  }

  function updatePanelOrPiece(
    sceneManifestId: string,
    kind: 'panel' | 'piece',
    itemId: string,
    patch: Partial<FieldPanelItem & FieldPieceItem>,
    immediate = false,
  ): void {
    const sceneId = formatManifestId(sceneManifestId);
    const scene = deps.getScenes().find((s) => s.manifestId === sceneId);
    if (!scene || !scene.tabletopStateAddr) return;

    const prefix = kind === 'panel' ? `panels.${itemId}` : `pieces.${itemId}`;
    const setMap: Record<string, unknown> = {};
    if (patch.mimetype !== undefined) setMap[`${prefix}.mimetype`] = patch.mimetype;
    if (patch.tin !== undefined) setMap[`${prefix}.tin`] = patch.tin;
    if (patch.linkedTo !== undefined) setMap[`${prefix}.linkedTo`] = patch.linkedTo;
    if (patch.locked !== undefined) setMap[`${prefix}.locked`] = patch.locked;
    if (patch.size) {
      setMap[`${prefix}.size.x`] = patch.size.x;
      setMap[`${prefix}.size.y`] = patch.size.y;
    }
    if (patch.pos) {
      setMap[`${prefix}.pos.x`] = patch.pos.x;
      setMap[`${prefix}.pos.y`] = patch.pos.y;
      setMap[`${prefix}.pos.z`] = patch.pos.z;
    }

    session.patchStateCacheOptimistic(scene.tabletopStateAddr, setMap);

    const throttleKey = `${scene.tabletopStateAddr}:${prefix}`;
    let throttled = panelThrottleMap.get(throttleKey);
    if (!throttled) {
      throttled = createThrottle((sMap: Record<string, unknown>, dKeys: string[]) => {
        void session.mutateState(scene.tabletopStateAddr, sMap, dKeys);
      }, PANEL_MUTATE_THROTTLE_MS);
      panelThrottleMap.set(throttleKey, throttled);
    }

    throttled(setMap, []);
    if (immediate) {
      throttled.flush();
    }
  }

  async function deletePanelOrPiece(
    sceneManifestId: string,
    kind: 'panel' | 'piece',
    itemId: string,
  ): Promise<void> {
    const sceneId = formatManifestId(sceneManifestId);
    const scene = deps.getScenes().find((s) => s.manifestId === sceneId);
    if (!scene || !scene.tabletopStateAddr) return;

    const prefix = kind === 'panel' ? `panels.${itemId}` : `pieces.${itemId}`;
    const throttleKey = `${scene.tabletopStateAddr}:${prefix}`;
    panelThrottleMap.get(throttleKey)?.cancel();
    panelThrottleMap.delete(throttleKey);

    const curEntries = session.getStateEntries(scene.tabletopStateAddr);
    const baseKeys = kind === 'panel' ? panelDeleteKeys(itemId) : pieceDeleteKeys(itemId);
    const extraKeys = Object.keys(curEntries).filter((k) => k.startsWith(`${prefix}.`));
    const deleteKeys = [...new Set([...baseKeys, ...extraKeys])];
    await session.mutateState(scene.tabletopStateAddr, {}, deleteKeys);
  }

  async function placeCharacterPiece(
    sceneManifestId: string,
    characterManifestId: string,
    pos: Partial<Vec3> = {},
    size: Partial<Vec2> = {},
  ): Promise<string> {
    const scene = deps.getScenes().find((s) => s.manifestId === formatManifestId(sceneManifestId));
    if (!scene) throw new Error(`Scene ${sceneManifestId} not found`);
    const pieceId = randomHex8();
    await session.mutateState(
      scene.tabletopStateAddr,
      buildPieceEntries(pieceId, characterManifestId, {
        locked: false,
        size: { x: size.x ?? 128, y: size.y ?? 128 },
        pos: { x: pos.x ?? 120, y: pos.y ?? 120, z: pos.z ?? 1 },
      }),
    );
    return pieceId;
  }

  async function saveTabletopTemplate(
    name?: string,
    sourceSceneManifestId?: string,
  ): Promise<string> {
    const sourceScene = sourceSceneManifestId
      ? deps.getScenes().find((s) => s.manifestId === formatManifestId(sourceSceneManifestId))
      : deps.getActiveScene();
    if (!sourceScene || !sourceScene.tabletopStateAddr) {
      throw new Error('Active scene tabletop is not available');
    }
    flushTabletopThrottles(sourceScene.tabletopStateAddr);
    await session.ensureStatesLoaded([sourceScene.tabletopStateAddr], false);

    const trimmedInput = name?.trim() ?? '';
    const resolvedName = trimmedInput || '新しいテンプレート';
    const creatorUid = session.currentUserId ? session.currentUserId.toLowerCase() : null;
    const ownerUsers: Record<string, number> = creatorUid ? { [creatorUid]: PERM_ALL } : {};

    const manifestBody = serializeManifestBody({
      meta: {
        scheme: SCHEME_TEMPLATE,
        auth: { default: PERM_READ_WRITE, users: { ...ownerUsers } },
      },
      states: [
        {
          binding: BINDING_SCENE_TABLETOP,
          ptr: 1,
          auth: { default: PERM_READ_WRITE, users: { ...ownerUsers } },
        },
      ],
    });

    const { manifest_id } = await session.api.newManifest(session.roomId, manifestBody);
    const newId = formatManifestId(manifest_id);
    const tplTabletopAddr = formatAddress64(newId, 1);

    const srcEntries = session.getStateEntries(sourceScene.tabletopStateAddr);
    const initialSet: Record<string, unknown> = {
      ...decodeEntriesForMutate(extractTabletopDataEntries(srcEntries)),
      name: resolvedName,
    };
    await session.mutateState(tplTabletopAddr, initialSet);
    await session.reloadManifests();
    return newId;
  }

  async function overwriteTabletopTemplate(
    templateManifestId: string,
    sourceSceneManifestId?: string,
  ): Promise<void> {
    const tplId = formatManifestId(templateManifestId);
    const tpl = templates.find((t) => t.manifestId === tplId);
    if (!tpl || !tpl.tabletopStateAddr) {
      throw new Error(`Template ${templateManifestId} not found`);
    }
    const sourceScene = sourceSceneManifestId
      ? deps.getScenes().find((s) => s.manifestId === formatManifestId(sourceSceneManifestId))
      : deps.getActiveScene();
    if (!sourceScene || !sourceScene.tabletopStateAddr) {
      throw new Error('Active scene tabletop is not available');
    }
    flushTabletopThrottles(sourceScene.tabletopStateAddr);
    await session.ensureStatesLoaded([tpl.tabletopStateAddr, sourceScene.tabletopStateAddr], false);

    const tplEntries = session.getStateEntries(tpl.tabletopStateAddr);
    const srcEntries = session.getStateEntries(sourceScene.tabletopStateAddr);
    const { set, deleteKeys } = buildTabletopReplaceDiff(tplEntries, srcEntries);
    if (Object.keys(set).length > 0 || deleteKeys.length > 0) {
      await session.mutateState(tpl.tabletopStateAddr, decodeEntriesForMutate(set), deleteKeys);
    }
  }

  async function applyTabletopTemplate(
    templateManifestId: string,
    targetSceneManifestId?: string,
  ): Promise<void> {
    const tplId = formatManifestId(templateManifestId);
    const tpl = templates.find((t) => t.manifestId === tplId);
    if (!tpl || !tpl.tabletopStateAddr) {
      throw new Error(`Template ${templateManifestId} not found`);
    }
    const targetScene = targetSceneManifestId
      ? deps.getScenes().find((s) => s.manifestId === formatManifestId(targetSceneManifestId))
      : deps.getActiveScene();
    if (!targetScene || !targetScene.tabletopStateAddr) {
      throw new Error('Active scene tabletop is not available');
    }

    cancelTabletopThrottles(targetScene.tabletopStateAddr);
    await session.ensureStatesLoaded([targetScene.tabletopStateAddr, tpl.tabletopStateAddr], false);

    const targetEntries = session.getStateEntries(targetScene.tabletopStateAddr);
    const tplEntries = session.getStateEntries(tpl.tabletopStateAddr);
    const { set, deleteKeys } = buildTabletopReplaceDiff(targetEntries, tplEntries);
    if (Object.keys(set).length > 0 || deleteKeys.length > 0) {
      await session.mutateState(
        targetScene.tabletopStateAddr,
        decodeEntriesForMutate(set),
        deleteKeys,
      );
    }

    const refreshedTpl = templates.find((t) => t.manifestId === tplId) ?? tpl;
    if (targetScene.manifestId === deps.getActiveScene()?.manifestId) {
      deps.applySceneMaterialYouIfNeeded(refreshedTpl);
    }
    if (targetScene.isLobby) {
      session.syncRoomMeta(undefined, refreshedTpl.bgi?.tin ?? refreshedTpl.bg?.tin ?? null);
    }
  }

  async function deleteTabletopTemplate(templateManifestId: string): Promise<void> {
    await session.tombstoneManifest(templateManifestId);
    await session.reloadManifests();
  }

  async function renameTabletopTemplate(
    templateManifestId: string,
    nextName: string,
  ): Promise<void> {
    const tplId = formatManifestId(templateManifestId);
    const trimmed = nextName.trim();
    if (!trimmed) return;
    const tpl = templates.find((t) => t.manifestId === tplId);
    if (!tpl || !tpl.tabletopStateAddr) {
      throw new Error(`Template ${templateManifestId} not found`);
    }
    if (tpl.name === trimmed) return;
    await session.mutateState(tpl.tabletopStateAddr, { name: trimmed }, []);
  }

  return {
    get templates() {
      return templates;
    },
    ensureTemplatesLoaded,
    flushTabletopThrottles,
    cancelTabletopThrottles,
    dispose,
    addPanel,
    updatePanelOrPiece,
    deletePanelOrPiece,
    placeCharacterPiece,
    saveTabletopTemplate,
    overwriteTabletopTemplate,
    applyTabletopTemplate,
    deleteTabletopTemplate,
    renameTabletopTemplate,
  };
}

export type TabletopStore = ReturnType<typeof createTabletopStore>;
