import { convertCcfoliaCharacter } from '../orfevre';
import {
  BINDING_CHARACTER_PROFILE,
  BINDING_CHARACTER_SECRET,
  BINDING_CHARACTER_STATUS,
  PERM_ALL,
  PERM_NONE,
  PERM_OWNERSHIP,
  PERM_READ,
  PERM_READ_WRITE,
  PERM_WRITE,
  SCHEME_CHARACTER,
  evalCAuth,
  formatAddress64,
  formatManifestId,
  serializeManifestBody,
} from '../roomAuth';
import {
  buildCharacterStatusMutation,
  buildPieceEntries,
  parseCharacterProfile,
  parseCharacterStatus,
  pieceDeleteKeys,
  randomHex32,
  randomHex8,
  sortCharactersByInitiative,
  toCanonicalProfileEntries,
} from '../roomParsers';
import type { CharacterView, SceneView } from '../types';
import type { RoomSessionStore } from './roomSession.svelte';
import type { CreateCharacterInput, UpdateCharacterStatusInput } from './types';

export interface CharactersStoreDeps {
  session: RoomSessionStore;
  getScenes: () => SceneView[];
  getActiveScene: () => SceneView | undefined;
  ensureSceneTabletopsLoaded: (sceneIds?: string[]) => Promise<void>;
}

/**
 * Character management sub-store: character list, explicit ownership,
 * on-demand Lazy Load of profile/status/secret states, CRUD, CCFOLIA import, and ownership transfer.
 */
export function createCharactersStore(deps: CharactersStoreDeps) {
  const { session } = deps;

  const characters = $derived.by<CharacterView[]>(() => {
    const list: CharacterView[] = [];
    for (const m of session.manifests) {
      if (m.scheme !== SCHEME_CHARACTER) continue;
      const profileEntry = m.states.find((s) => s.binding === BINDING_CHARACTER_PROFILE);
      const statusEntry = m.states.find((s) => s.binding === BINDING_CHARACTER_STATUS);
      const secretEntry = m.states.find((s) => s.binding === BINDING_CHARACTER_SECRET);

      const profileAddr = profileEntry?.addrHex ?? formatAddress64(m.manifestId, 1);
      const statusAddr = statusEntry?.addrHex ?? formatAddress64(m.manifestId, 2);
      const secretAddr = secretEntry?.addrHex ?? formatAddress64(m.manifestId, 3);

      const statusBits = statusEntry
        ? evalCAuth(statusEntry.auth, session.postmaskTable, session.currentUserId)
        : 0;
      const canReadStatus = session.canReadRoom && (statusBits & PERM_READ) !== 0;
      const canWriteStatus = session.canReadRoom && (statusBits & PERM_WRITE) !== 0;

      const pEntries = session.getStateEntries(profileAddr);
      const sEntries = canReadStatus ? session.getStateEntries(statusAddr) : {};

      const profile = parseCharacterProfile(pEntries, `Character ${m.manifestId}`);
      const status = canReadStatus
        ? parseCharacterStatus(sEntries)
        : { initiative: null, statuses: [], parameters: [] };

      const ownerUserIdSet = new Set<string>();
      if (m.metaAuth?.users) {
        for (const [uid, bits] of Object.entries(m.metaAuth.users)) {
          if ((bits & PERM_OWNERSHIP) !== 0) {
            const norm = uid.trim().toLowerCase();
            if (norm) ownerUserIdSet.add(norm);
          }
        }
      }

      list.push({
        manifestId: m.manifestId,
        profileStateAddr: profileAddr,
        statusStateAddr: statusAddr,
        secretStateAddr: secretAddr,
        ownerUserIds: [...ownerUserIdSet],
        name: profile.name,
        picture: profile.picture,
        icon: profile.icon,
        canReadStatus,
        canWriteStatus,
        initiative: status.initiative,
        statuses: status.statuses,
        parameters: status.parameters,
        emotions: profile.emotions,
        memo: profile.memo,
        refUrl: profile.refUrl,
        chatPalette: profile.chatPalette,
      });
    }
    return sortCharactersByInitiative(list);
  });

  function isExplicitCharacterOwner(char: CharacterView): boolean {
    const uid = session.currentUserId?.trim().toLowerCase();
    if (!uid) return false;
    return char.ownerUserIds.some((ownerUid) => ownerUid.trim().toLowerCase() === uid);
  }

  function canEditCharacter(char: CharacterView): boolean {
    return (
      session.canWriteRoom &&
      (session.canWriteState(char.profileStateAddr) || session.canOwnManifest(char.manifestId))
    );
  }

  function canDeleteCharacter(char: CharacterView): boolean {
    return session.canWriteRoom && session.canOwnManifest(char.manifestId);
  }

  const ownedCharacters = $derived(
    characters.filter((char) => isExplicitCharacterOwner(char)),
  );

  /** Lazily loads `profile` + `status` states for all characters in the room (e.g. when opening roster). */
  async function ensureAllCharactersLoaded(): Promise<void> {
    const addrs: string[] = [];
    for (const m of session.manifests) {
      if (m.scheme !== SCHEME_CHARACTER) continue;
      const prof = m.states.find((s) => s.binding === BINDING_CHARACTER_PROFILE);
      const stat = m.states.find((s) => s.binding === BINDING_CHARACTER_STATUS);
      if (prof) addrs.push(prof.addrHex);
      if (stat) addrs.push(stat.addrHex);
    }
    await session.ensureStatesLoaded(addrs, false);
  }

  /** Lazily loads a single character's `profile`, `status`, and optionally `secret` state. */
  async function ensureCharacterLoaded(
    characterManifestId: string,
    includeSecret = false,
  ): Promise<void> {
    const id = formatManifestId(characterManifestId);
    const m = session.manifests.find(
      (item) => item.manifestId === id && item.scheme === SCHEME_CHARACTER,
    );
    if (!m) return;
    const addrs: string[] = [];
    const prof = m.states.find((s) => s.binding === BINDING_CHARACTER_PROFILE);
    const stat = m.states.find((s) => s.binding === BINDING_CHARACTER_STATUS);
    const sec = m.states.find((s) => s.binding === BINDING_CHARACTER_SECRET);
    if (prof) addrs.push(prof.addrHex);
    if (stat) addrs.push(stat.addrHex);
    if (includeSecret && sec) addrs.push(sec.addrHex);
    await session.ensureStatesLoaded(addrs, false);
  }

  function buildCharacterManifestBody(hideStatus: boolean): string {
    const uid = session.currentUserId;
    const ownerMap: Record<string, number> = uid ? { [uid]: PERM_ALL } : {};
    return serializeManifestBody({
      meta: {
        scheme: SCHEME_CHARACTER,
        auth: { default: PERM_READ, users: { ...ownerMap } },
      },
      states: [
        {
          binding: BINDING_CHARACTER_PROFILE,
          ptr: 1,
          auth: { default: PERM_READ, users: { ...ownerMap } },
        },
        {
          binding: BINDING_CHARACTER_STATUS,
          ptr: 2,
          auth: {
            default: hideStatus ? PERM_NONE : PERM_READ_WRITE,
            users: { ...ownerMap },
          },
        },
        {
          binding: BINDING_CHARACTER_SECRET,
          ptr: 3,
          auth: { default: PERM_NONE, users: { ...ownerMap } },
        },
      ],
    });
  }

  async function createCharacter(input: CreateCharacterInput): Promise<string> {
    const manifestBody = buildCharacterManifestBody(Boolean(input.hideStatus));
    const { manifest_id } = await session.api.newManifest(session.roomId, manifestBody);
    const charId = formatManifestId(manifest_id);

    const profileSet = toCanonicalProfileEntries({
      name: input.name,
      picture: input.picture,
      icon: input.icon,
      memo: input.memo,
      externalUrl: input.refUrl,
      chatPalette: input.chatPalette,
      faces: input.emotions,
    });
    await session.api.mutateState(session.roomId, formatAddress64(charId, 1), profileSet);

    const { set: statusSet } = buildCharacterStatusMutation({
      initiative: input.initiative,
      statuses: input.statuses,
      parameters: input.parameters,
    });
    if (Object.keys(statusSet).length > 0) {
      await session.api.mutateState(session.roomId, formatAddress64(charId, 2), statusSet);
    }

    await session.api.mutateState(session.roomId, formatAddress64(charId, 3), {
      pepper: randomHex32(),
    });

    const activeScene = deps.getActiveScene();
    if (activeScene?.tabletopStateAddr) {
      await session.mutateState(
        activeScene.tabletopStateAddr,
        buildPieceEntries(randomHex8(), charId),
      );
    }

    await session.reloadManifests();
    return charId;
  }

  async function updateCharacter(
    ch: CharacterView,
    input: CreateCharacterInput,
  ): Promise<void> {
    const profileSet = toCanonicalProfileEntries({
      name: input.name,
      picture: input.picture,
      icon: input.icon,
      memo: input.memo ?? '',
      externalUrl: input.refUrl ?? '',
      chatPalette: input.chatPalette ?? [],
      faces: (input.emotions ?? []).map((e) => ({
        label: e.label,
        ...(e.icon ? { icon: e.icon } : {}),
      })),
    });
    const profileDeletes: string[] = [];
    if (!input.picture) profileDeletes.push('picture');
    if (!input.icon) profileDeletes.push('icon');
    await session.mutateState(ch.profileStateAddr, profileSet, profileDeletes);

    const { set: statusSet, deleteKeys: statusDeletes } = buildCharacterStatusMutation(
      {
        initiative: input.initiative ?? null,
        statuses: input.statuses ?? [],
        parameters: input.parameters ?? [],
      },
      { statuses: ch.statuses, parameters: ch.parameters },
    );

    if (ch.canWriteStatus && (Object.keys(statusSet).length > 0 || statusDeletes.length > 0)) {
      await session.mutateState(ch.statusStateAddr, statusSet, statusDeletes);
    }

    const manifest = session.manifests.find((m) => m.manifestId === ch.manifestId);
    const statusState = manifest?.states.find((s) => s.binding === BINDING_CHARACTER_STATUS);
    const targetDefaultStatusAuth = input.hideStatus ? PERM_NONE : PERM_READ_WRITE;
    if (manifest && statusState && statusState.auth.default !== targetDefaultStatusAuth) {
      const uid = session.currentUserId?.toLowerCase();
      await session.persistManifestFrom(manifest, {
        states: manifest.states.map((s) => {
          if (s.binding !== BINDING_CHARACTER_STATUS) {
            return { binding: s.binding, ptr: s.ptr, auth: s.auth };
          }
          const nextUsers = { ...s.auth.users };
          if (uid && !(uid in nextUsers)) nextUsers[uid] = PERM_ALL;
          return {
            binding: s.binding,
            ptr: s.ptr,
            auth: { default: targetDefaultStatusAuth, users: nextUsers },
          };
        }),
      });
    }
  }

  async function importCcfoliaCharacter(
    ccfoliaJson: string | Record<string, unknown>,
  ): Promise<string> {
    const converted = await convertCcfoliaCharacter(ccfoliaJson);
    const manifestBody = buildCharacterManifestBody(converted.hide_status);
    const { manifest_id } = await session.api.newManifest(session.roomId, manifestBody);
    const charId = formatManifestId(manifest_id);

    const profileSet = toCanonicalProfileEntries({
      name: converted.name,
      icon: converted.icon_url,
      memo: converted.memo,
      externalUrl: converted.external_url,
      chatPalette: converted.chat_palette,
      faces: converted.faces.map((f) => ({ label: f.label, icon: f.icon_url })),
    });
    const { set: statusSet } = buildCharacterStatusMutation({
      initiative: converted.initiative,
      statuses: converted.statuses.map((s) => {
        const valNum = Number(s.value);
        const maxNum = s.max !== undefined && s.max !== '' ? Number(s.max) : Number.NaN;
        return {
          label: s.label,
          value: Number.isFinite(valNum) ? valNum : 0,
          ...(Number.isFinite(maxNum) ? { max: maxNum } : {}),
        };
      }),
      parameters: converted.params,
    });
    await session.api.mutateState(session.roomId, formatAddress64(charId, 1), profileSet);
    if (Object.keys(statusSet).length > 0) {
      await session.api.mutateState(session.roomId, formatAddress64(charId, 2), statusSet);
    }
    await session.api.mutateState(session.roomId, formatAddress64(charId, 3), {
      pepper: randomHex32(),
    });

    const activeScene = deps.getActiveScene();
    if (activeScene?.tabletopStateAddr) {
      await session.mutateState(
        activeScene.tabletopStateAddr,
        buildPieceEntries(randomHex8(), charId),
      );
    }

    await session.reloadManifests();
    return charId;
  }

  async function updateCharacterStatus(
    characterManifestId: string,
    updates: UpdateCharacterStatusInput,
  ): Promise<void> {
    const charId = formatManifestId(characterManifestId);
    const ch = characters.find((c) => c.manifestId === charId);
    const statusAddr = ch?.statusStateAddr ?? formatAddress64(charId, 2);
    const { set, deleteKeys } = buildCharacterStatusMutation(updates);
    await session.mutateState(statusAddr, set, deleteKeys);
  }

  async function deleteCharacter(characterManifestId: string): Promise<void> {
    const charId = formatManifestId(characterManifestId);
    await session.tombstoneManifest(charId);
    await deps.ensureSceneTabletopsLoaded();

    for (const scene of deps.getScenes()) {
      if (!scene.tabletopStateAddr) continue;
      const linkedPieces = scene.pieces.filter(
        (piece) => piece.linkedTo && formatManifestId(piece.linkedTo) === charId,
      );
      if (linkedPieces.length === 0) continue;
      if (!session.canWriteState(scene.tabletopStateAddr)) continue;

      const curEntries = session.getStateEntries(scene.tabletopStateAddr);
      const deleteKeys = new Set<string>();
      for (const piece of linkedPieces) {
        const prefix = `pieces.${piece.id}`;
        for (const k of Object.keys(curEntries)) {
          if (k.startsWith(`${prefix}.`)) deleteKeys.add(k);
        }
        for (const dk of pieceDeleteKeys(piece.id)) {
          deleteKeys.add(dk);
        }
      }

      if (deleteKeys.size > 0) {
        try {
          await session.mutateState(scene.tabletopStateAddr, {}, [...deleteKeys]);
        } catch {
          // Best-effort cleanup if caller lacks write permission on that scene
        }
      }
    }

    await session.reloadManifests();
  }

  async function transferCharacterOwnership(
    characterManifestId: string,
    targetUserId: string,
  ): Promise<void> {
    const charId = formatManifestId(characterManifestId);
    const normUid = targetUserId.trim().toLowerCase();
    if (!normUid) throw new Error('移管先ユーザが指定されていません');
    const manifest = session.manifests.find((m) => m.manifestId === charId);
    if (!manifest || manifest.scheme !== SCHEME_CHARACTER) {
      throw new Error(`Character manifest ${charId} not found`);
    }

    const nextOwnerUsers: Record<string, number> = { [normUid]: PERM_ALL };
    const nextStates = manifest.states.map((s) => {
      let defaultBits = s.auth.default;
      if (s.binding === BINDING_CHARACTER_PROFILE) {
        defaultBits = PERM_READ;
      } else if (s.binding === BINDING_CHARACTER_SECRET) {
        defaultBits = PERM_NONE;
      }
      return {
        binding: s.binding,
        ptr: s.ptr,
        auth: { default: defaultBits, users: { ...nextOwnerUsers } },
      };
    });

    await session.persistManifestFrom(manifest, {
      meta: {
        scheme: SCHEME_CHARACTER,
        parents: manifest.parents,
        extra: manifest.extraMeta,
        auth: { default: PERM_READ, users: { ...nextOwnerUsers } },
      },
      states: nextStates,
    });
  }

  return {
    get characters() {
      return characters;
    },
    get ownedCharacters() {
      return ownedCharacters;
    },
    isExplicitCharacterOwner,
    canEditCharacter,
    canDeleteCharacter,
    ensureAllCharactersLoaded,
    ensureCharacterLoaded,
    createCharacter,
    updateCharacter,
    importCcfoliaCharacter,
    updateCharacterStatus,
    deleteCharacter,
    transferCharacterOwnership,
  };
}

export type CharactersStore = ReturnType<typeof createCharactersStore>;
