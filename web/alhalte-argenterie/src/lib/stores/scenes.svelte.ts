import { applyMaterialYouFromImageUrl } from '../materialYou';
import {
  BINDING_CHARACTER_PROFILE,
  BINDING_CHARACTER_STATUS,
  BINDING_SCENE_EPHEMERAL,
  BINDING_SCENE_LOG_PREFIX,
  BINDING_SCENE_TABLETOP,
  PERM_ALL,
  PERM_NONE,
  PERM_READ,
  PERM_READ_WRITE,
  ROOT_MANIFEST_ID,
  SCHEME_CHARACTER,
  SCHEME_SCENE,
  formatAddress64,
  formatManifestId,
  serializeManifestBody,
  type AuthMap,
} from '../roomAuth';
import {
  buildPieceEntries,
  isTabletopDataKey,
  parseSceneDag,
  parseStateLeaf,
  randomHex8,
  unquoteTomlSegment,
} from '../roomParsers';
import type {
  BackdropImage,
  BackgroundImage,
  BgmTrack,
  CharacterView,
  LogTabRef,
  ManifestResourceEntry,
  SceneView,
  TabletopTemplateView,
} from '../types';
import type { RoomSessionStore } from './roomSession.svelte';
import type { CreateSceneOptions, SplitSceneTargetSpec } from './types';

export interface ScenesStoreDeps {
  session: RoomSessionStore;
  buildTabRef: (manifestId: string, ch: ManifestResourceEntry, isGlobal: boolean) => LogTabRef;
  getGlobalTabs: () => LogTabRef[];
  getTemplates: () => TabletopTemplateView[];
  getCharacters: () => CharacterView[];
  getActiveTabAddr: () => string;
  setActiveTabAddr: (addr: string) => void;
  catchupChannel: (addr: string) => Promise<unknown>;
}

/**
 * Scene DAG sub-store: scene list, active scene switching with Lazy Load,
 * scene creation/splitting/renaming/permissions, BGM/BGI/BG, and Material You theming.
 */
export function createScenesStore(deps: ScenesStoreDeps) {
  const { session } = deps;

  let activeSceneId = $state<string>(ROOT_MANIFEST_ID);
  let sceneSwitching = $state(false);
  let sceneSwitchToken = 0;
  let lastAppliedBgiTin: string | null = null;

  const scenes = $derived.by<SceneView[]>(() =>
    parseSceneDag(
      session.manifests,
      (addr) => session.getStateEntries(addr),
      (m) =>
        m.channels
          .filter((ch) => ch.binding.startsWith(BINDING_SCENE_LOG_PREFIX))
          .map((ch) => deps.buildTabRef(m.manifestId, ch, false)),
    ),
  );

  const lobbyScene = $derived(scenes.find((s) => s.isLobby));
  const activeScene = $derived(
    scenes.find((s) => s.manifestId === activeSceneId) ?? scenes[0],
  );

  const activeBgms = $derived(activeScene?.bgms ?? []);
  const activeBgi = $derived(activeScene?.bgi);
  const activeBg = $derived(activeScene?.bg);

  const canWriteTabletop = $derived(session.canWriteState(activeScene?.tabletopStateAddr));
  const canCreateLocalTab = $derived(
    Boolean(activeScene) && session.canOwnManifest(activeScene!.manifestId),
  );
  const canCreateGlobalTab = $derived(session.isRoomOwner);
  const canSplitScene = $derived(
    Boolean(activeScene) &&
      session.canWriteRoom &&
      (session.isRoomOwner || session.canOwnManifest(activeScene!.manifestId)),
  );

  function applySceneMaterialYouIfNeeded(
    scene: { bgi?: BackgroundImage; bg?: BackdropImage } | undefined,
  ): void {
    const tin = scene?.bg?.tin || scene?.bgi?.tin || '';
    if (tin === lastAppliedBgiTin) return;
    lastAppliedBgiTin = tin;
    const url = tin ? session.api.downloadUrl(tin) : null;
    void applyMaterialYouFromImageUrl(url);
  }

  /** Lazily loads tabletop states for all (or selected) scenes so scene names & pieces are available. */
  async function ensureSceneTabletopsLoaded(sceneIds?: string[]): Promise<void> {
    const filterSet = sceneIds ? new Set(sceneIds.map(formatManifestId)) : null;
    const addrs: string[] = [];
    for (const s of scenes) {
      if (filterSet && !filterSet.has(s.manifestId)) continue;
      if (s.tabletopStateAddr) addrs.push(s.tabletopStateAddr);
    }
    await session.ensureStatesLoaded(addrs, false);
  }

  async function setActiveScene(sceneManifestId: string): Promise<void> {
    const id = formatManifestId(sceneManifestId);
    const target = scenes.find((s) => s.manifestId === id);
    if (!target) return;

    const token = ++sceneSwitchToken;
    sceneSwitching = true;
    activeSceneId = id;
    try {
      if (target.tabletopStateAddr) {
        await session.ensureStatesLoaded([target.tabletopStateAddr], false);
      }
      if (token !== sceneSwitchToken) return;

      // Lazily load profile + status for pieces placed on the newly active scene
      const refreshed = scenes.find((s) => s.manifestId === id) ?? target;
      const placedIds = new Set(
        refreshed.pieces
          .map((p) => p.linkedTo?.trim())
          .filter((cid): cid is string => Boolean(cid))
          .map(formatManifestId),
      );
      if (placedIds.size > 0) {
        const charAddrs: string[] = [];
        for (const m of session.manifests) {
          if (m.scheme !== SCHEME_CHARACTER || !placedIds.has(m.manifestId)) continue;
          const prof = m.states.find((s) => s.binding === BINDING_CHARACTER_PROFILE);
          const stat = m.states.find((s) => s.binding === BINDING_CHARACTER_STATUS);
          if (prof) charAddrs.push(prof.addrHex);
          if (stat) charAddrs.push(stat.addrHex);
        }
        await session.ensureStatesLoaded(charAddrs, false);
      }
      if (token !== sceneSwitchToken) return;

      applySceneMaterialYouIfNeeded(scenes.find((s) => s.manifestId === id) ?? refreshed);

      const firstReadableLocal = refreshed.localTabs.find((t) => t.canRead);
      const firstReadableGlobal = deps.getGlobalTabs().find((t) => t.canRead);
      const nextTab = firstReadableLocal ?? firstReadableGlobal;
      if (nextTab) {
        deps.setActiveTabAddr(nextTab.addrHex);
        await deps.catchupChannel(nextTab.addrHex);
      }
    } finally {
      if (token === sceneSwitchToken) {
        sceneSwitching = false;
      }
    }
  }

  async function createScene(
    name: string,
    options: CreateSceneOptions = {},
  ): Promise<string> {
    const creatorUid = session.currentUserId ? session.currentUserId.toLowerCase() : null;
    const isSecret = Boolean(options.isSecret);
    const allowedSet = new Set(
      (options.allowedUserIds ?? [])
        .map((u) => u.trim().toLowerCase())
        .filter((u) => u.length > 0),
    );

    const creatorUsers: Record<string, number> = creatorUid ? { [creatorUid]: PERM_ALL } : {};
    let metaAuth: AuthMap = { default: PERM_READ_WRITE, users: { ...creatorUsers } };
    let rwAuth: AuthMap = { default: PERM_READ_WRITE, users: { ...creatorUsers } };

    if (isSecret) {
      const metaUsers = { ...creatorUsers };
      const rwUsers = { ...creatorUsers };
      for (const allowedUid of allowedSet) {
        if (allowedUid !== creatorUid) {
          metaUsers[allowedUid] = PERM_READ;
          rwUsers[allowedUid] = PERM_READ_WRITE;
        }
      }
      metaAuth = { default: PERM_NONE, users: metaUsers };
      rwAuth = { default: PERM_NONE, users: rwUsers };
    }
    const stateAuth: AuthMap = { default: rwAuth.default, users: { ...rwAuth.users } };
    const channelAuth: AuthMap = { default: rwAuth.default, users: { ...rwAuth.users } };

    const trimmedName = name.trim();
    const hasName = trimmedName.length > 0;
    const tabs = options.tabs && options.tabs.length > 0 ? options.tabs : ['シーン'];
    const parents = (options.parents ?? []).map(formatManifestId);

    const manifestBody = serializeManifestBody({
      meta: {
        scheme: SCHEME_SCENE,
        parents,
        auth: metaAuth,
      },
      states: [
        {
          binding: BINDING_SCENE_TABLETOP,
          ptr: 1,
          auth: stateAuth,
        },
      ],
      channels: tabs.map((tab, idx) => ({
        binding: `${BINDING_SCENE_LOG_PREFIX}${tab}`,
        ptr: idx + 1,
        auth: { default: channelAuth.default, users: { ...channelAuth.users } },
      })),
      ephemerals: [
        {
          binding: BINDING_SCENE_EPHEMERAL,
          ptr: 1,
          auth: { default: channelAuth.default, users: { ...channelAuth.users } },
        },
      ],
    });

    const { manifest_id } = await session.api.newManifest(session.roomId, manifestBody);
    const newId = formatManifestId(manifest_id);
    const tabletopAddr = formatAddress64(newId, 1);

    const initialSet: Record<string, unknown> = {};
    if (options.copyTabletopFrom) {
      const copyId = formatManifestId(options.copyTabletopFrom);
      const src =
        scenes.find((s) => s.manifestId === copyId) ??
        deps.getTemplates().find((t) => t.manifestId === copyId);
      if (src?.tabletopStateAddr) {
        await session.ensureStatesLoaded([src.tabletopStateAddr], false);
        const srcEntries = session.getStateEntries(src.tabletopStateAddr);
        for (const [k, v] of Object.entries(srcEntries)) {
          if (!isTabletopDataKey(k)) continue;
          if (options.initialPieces !== undefined && k.startsWith('pieces.')) continue;
          const decoded = parseStateLeaf(v);
          if (decoded !== undefined) {
            initialSet[k] = decoded;
          }
        }
      }
    }
    if (hasName) {
      initialSet.name = trimmedName;
    }
    for (const rawUid of options.assignedUserIds ?? []) {
      const assignedUid = rawUid.trim().toLowerCase();
      if (assignedUid) {
        initialSet[`argenterie.meta.users.${assignedUid}`] = true;
      }
    }
    for (const piece of options.initialPieces ?? []) {
      const pid = piece.id || randomHex8();
      Object.assign(
        initialSet,
        buildPieceEntries(pid, piece.linkedTo, {
          locked: piece.locked,
          size: piece.size,
          pos: piece.pos,
        }),
      );
    }
    if (Object.keys(initialSet).length > 0) {
      await session.mutateState(tabletopAddr, initialSet);
    }
    await session.reloadManifests();
    return newId;
  }

  async function splitScenes(
    sourceSceneManifestId: string,
    targets: SplitSceneTargetSpec[],
    options: { remainingUsersByExistingScene?: Record<string, string[]> } = {},
  ): Promise<string[]> {
    const parentId = formatManifestId(sourceSceneManifestId);
    await ensureSceneTabletopsLoaded([parentId]);
    const sourceScene = scenes.find((s) => s.manifestId === parentId);
    const sourcePieces = sourceScene?.pieces ?? [];

    const createdIds: string[] = [];
    for (const target of targets) {
      const targetUserIds = [
        ...new Set(
          target.userIds.map((u) => u.trim().toLowerCase()).filter((u) => u.length > 0),
        ),
      ];
      const targetUserSet = new Set(targetUserIds);
      const allChars = deps.getCharacters();
      const piecesToCopy = sourcePieces.filter((p) => {
        if (!p.linkedTo) return false;
        const linkedCharId = formatManifestId(p.linkedTo);
        const ch = allChars.find((c) => c.manifestId === linkedCharId);
        if (!ch) return false;
        return ch.ownerUserIds.some((uid) => targetUserSet.has(uid.toLowerCase()));
      });

      const id = await createScene(target.name ?? '', {
        parents: [parentId],
        isSecret: target.isSecret,
        allowedUserIds: targetUserIds,
        assignedUserIds: targetUserIds,
        copyTabletopFrom: target.templateSceneId ?? undefined,
        initialPieces: piecesToCopy,
      });
      createdIds.push(id);
    }

    if (options.remainingUsersByExistingScene) {
      for (const [rawSceneId, remainingList] of Object.entries(
        options.remainingUsersByExistingScene,
      )) {
        const sceneId = formatManifestId(rawSceneId);
        const existingScene = scenes.find((s) => s.manifestId === sceneId);
        if (!existingScene || !existingScene.tabletopStateAddr) continue;
        await session.ensureStatesLoaded([existingScene.tabletopStateAddr], false);

        const remainingSet = new Set(
          remainingList.map((u) => u.trim().toLowerCase()).filter((u) => u.length > 0),
        );
        const existingEntries = session.getStateEntries(existingScene.tabletopStateAddr);
        const deleteKeys: string[] = [];
        for (const k of Object.keys(existingEntries)) {
          const match = /^argenterie\.meta\.users\.(.+)$/.exec(k);
          if (match) {
            const uid = unquoteTomlSegment(match[1]).trim().toLowerCase();
            if (!remainingSet.has(uid)) {
              deleteKeys.push(k);
            }
          }
        }
        const setMap: Record<string, unknown> = {};
        for (const uid of remainingSet) {
          setMap[`argenterie.meta.users.${uid}`] = true;
        }
        if (Object.keys(setMap).length > 0 || deleteKeys.length > 0) {
          await session.mutateState(existingScene.tabletopStateAddr, setMap, deleteKeys);
        }
      }
    }

    return createdIds;
  }

  async function renameScene(sceneManifestId: string, nextName: string): Promise<void> {
    const id = formatManifestId(sceneManifestId);
    const scene = scenes.find((s) => s.manifestId === id);
    if (!scene || !scene.tabletopStateAddr) return;
    const trimmed = nextName.trim();
    if (trimmed) {
      await session.mutateState(scene.tabletopStateAddr, { name: trimmed }, []);
    } else {
      await session.mutateState(scene.tabletopStateAddr, {}, ['name']);
    }
  }

  async function updateSceneAuth(sceneManifestId: string, nextAuth: AuthMap): Promise<void> {
    const targetId = formatManifestId(sceneManifestId);
    const manifest = session.manifests.find((m) => m.manifestId === targetId);
    if (!manifest) throw new Error(`Manifest ${targetId} not found`);

    const normalizedUsers: Record<string, number> = {};
    for (const [uid, bits] of Object.entries(nextAuth.users)) {
      const norm = uid.trim().toLowerCase();
      if (norm) normalizedUsers[norm] = bits & PERM_ALL;
    }
    const cleanAuth: AuthMap = {
      default: nextAuth.default & PERM_ALL,
      users: normalizedUsers,
    };

    const isRoot = targetId === ROOT_MANIFEST_ID;
    const prevTabletop = manifest.states.find((s) => s.binding === BINDING_SCENE_TABLETOP);
    const prevSceneDefault = isRoot
      ? (prevTabletop?.auth.default ?? PERM_READ_WRITE)
      : (manifest.metaAuth?.default ?? prevTabletop?.auth.default ?? PERM_READ_WRITE);

    const cloneAuth = (): AuthMap => ({
      default: cleanAuth.default,
      users: { ...cleanAuth.users },
    });

    const nextStates = manifest.states.map((s) =>
      s.binding === BINDING_SCENE_TABLETOP
        ? { binding: s.binding, ptr: s.ptr, auth: cloneAuth() }
        : { binding: s.binding, ptr: s.ptr, auth: s.auth },
    );

    const nextChannels = manifest.channels.map((c) => {
      if (!c.binding.startsWith(BINDING_SCENE_LOG_PREFIX)) {
        return { binding: c.binding, ptr: c.ptr, auth: c.auth };
      }
      if (c.auth.default !== prevSceneDefault) {
        const patchedUsers = { ...c.auth.users };
        for (const [uid, bits] of Object.entries(cleanAuth.users)) {
          if (bits === PERM_NONE) {
            patchedUsers[uid] = PERM_NONE;
          }
        }
        return {
          binding: c.binding,
          ptr: c.ptr,
          auth: { default: c.auth.default, users: patchedUsers },
        };
      }
      return { binding: c.binding, ptr: c.ptr, auth: cloneAuth() };
    });

    const nextEphemerals = manifest.ephemerals.map((e) =>
      e.binding === BINDING_SCENE_EPHEMERAL
        ? { binding: e.binding, ptr: e.ptr, auth: cloneAuth() }
        : { binding: e.binding, ptr: e.ptr, auth: e.auth },
    );

    if (isRoot) {
      await session.persistManifestFrom(manifest, {
        states: nextStates,
        channels: nextChannels,
        ephemerals: nextEphemerals,
      });
      return;
    }

    await session.persistManifestFrom(manifest, {
      meta: {
        scheme: manifest.scheme ?? SCHEME_SCENE,
        parents: manifest.parents,
        extra: manifest.extraMeta,
        auth: cloneAuth(),
      },
      states: nextStates,
      channels: nextChannels,
      ephemerals: nextEphemerals,
    });
  }

  async function setBgi(sceneManifestId: string, bgi: BackgroundImage | null): Promise<void> {
    const scene = scenes.find((s) => s.manifestId === formatManifestId(sceneManifestId));
    if (!scene) throw new Error(`Scene ${sceneManifestId} not found`);

    if (bgi === null) {
      await session.mutateState(scene.tabletopStateAddr, {}, [
        'bgi.mimetype',
        'bgi.tin',
        'bgi.size.x',
        'bgi.size.y',
      ]);
      if (scene.manifestId === activeScene?.manifestId) {
        applySceneMaterialYouIfNeeded({ bgi: undefined, bg: scene.bg });
      }
      if (scene.isLobby) {
        session.syncRoomMeta(undefined, scene.bg?.tin ?? null);
      }
      return;
    }

    await session.mutateState(scene.tabletopStateAddr, {
      'bgi.mimetype': bgi.mimetype,
      'bgi.tin': bgi.tin,
      'bgi.size.x': bgi.size.x,
      'bgi.size.y': bgi.size.y,
    });
    if (scene.manifestId === activeScene?.manifestId) {
      applySceneMaterialYouIfNeeded({ bgi, bg: scene.bg });
    }
    if (scene.isLobby) {
      session.syncRoomMeta(undefined, bgi.tin);
    }
  }

  async function setBg(sceneManifestId: string, bg: BackdropImage | null): Promise<void> {
    const scene = scenes.find((s) => s.manifestId === formatManifestId(sceneManifestId));
    if (!scene) throw new Error(`Scene ${sceneManifestId} not found`);

    if (bg === null) {
      await session.mutateState(scene.tabletopStateAddr, {}, ['bg.mimetype', 'bg.tin']);
      if (scene.manifestId === activeScene?.manifestId) {
        applySceneMaterialYouIfNeeded({ bgi: scene.bgi, bg: undefined });
      }
      if (scene.isLobby) {
        session.syncRoomMeta(undefined, scene.bgi?.tin ?? null);
      }
      return;
    }

    await session.mutateState(scene.tabletopStateAddr, {
      'bg.mimetype': bg.mimetype,
      'bg.tin': bg.tin,
    });
    if (scene.manifestId === activeScene?.manifestId) {
      applySceneMaterialYouIfNeeded({ bgi: scene.bgi, bg });
    }
    if (scene.isLobby && !scene.bgi) {
      session.syncRoomMeta(undefined, bg.tin);
    }
  }

  async function setBgm(sceneManifestId: string, bgms: BgmTrack[]): Promise<void> {
    const scene = scenes.find((s) => s.manifestId === formatManifestId(sceneManifestId));
    if (!scene) throw new Error(`Scene ${sceneManifestId} not found`);

    const existingEntries = session.getStateEntries(scene.tabletopStateAddr);
    const deleteKeys = Object.keys(existingEntries).filter((k) => k.startsWith('bgms.'));
    const setMap: Record<string, unknown> = {};
    for (const track of bgms) {
      setMap[`bgms.${track.id}.mimetype`] = track.mimetype;
      setMap[`bgms.${track.id}.tin`] = track.tin;
      if (track.name) setMap[`bgms.${track.id}.name`] = track.name;
    }
    const filteredDeletes = deleteKeys.filter((k) => !(k in setMap));
    await session.mutateState(scene.tabletopStateAddr, setMap, filteredDeletes);
  }

  return {
    get activeSceneId() {
      return activeSceneId;
    },
    set activeSceneId(id: string) {
      activeSceneId = id;
    },
    get sceneSwitching() {
      return sceneSwitching;
    },
    get scenes() {
      return scenes;
    },
    get lobbyScene() {
      return lobbyScene;
    },
    get activeScene() {
      return activeScene;
    },
    get activeBgms() {
      return activeBgms;
    },
    get activeBgi() {
      return activeBgi;
    },
    get activeBg() {
      return activeBg;
    },
    get canWriteTabletop() {
      return canWriteTabletop;
    },
    get canCreateLocalTab() {
      return canCreateLocalTab;
    },
    get canCreateGlobalTab() {
      return canCreateGlobalTab;
    },
    get canSplitScene() {
      return canSplitScene;
    },
    applySceneMaterialYouIfNeeded,
    ensureSceneTabletopsLoaded,
    setActiveScene,
    createScene,
    splitScenes,
    renameScene,
    updateSceneAuth,
    setBgi,
    setBg,
    setBgm,
  };
}

export type ScenesStore = ReturnType<typeof createScenesStore>;
