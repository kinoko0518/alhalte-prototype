<script lang="ts">
  import {
    Button,
    Dialog,
    Divider,
    IconButton,
    LinearProgress,
    List,
    ListItem,
    MenuItem,
    TextField,
  } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import type { AlhalteApi } from '../../lib/api';
  import {
    BINDING_LOBBY_LOG_PREFIX,
    BINDING_SCENE_LOG_PREFIX,
    BINDING_SCENE_TABLETOP,
    PERM_ALL,
    PERM_NONE,
    PERM_OWNERSHIP,
    PERM_READ,
    PERM_READ_WRITE,
    PERM_WRITE,
    ROOT_MANIFEST_ID,
    formatManifestId,
    parseAddress64,
  } from '../../lib/roomAuth';
  import type { RoomStore } from '../../lib/roomStore.svelte';
  import type { AuthMap, ParsedManifest, UserProfile } from '../../lib/types';
  import AdaptiveMenu from '../ui/AdaptiveMenu.svelte';
  import EntityAvatar from '../ui/EntityAvatar.svelte';
  import UserLookupDialog from './UserLookupDialog.svelte';

  export type ResourceSettingsMode = 'scene' | 'tab-edit' | 'tab-create';

  interface Props {
    open?: boolean;
    mode: ResourceSettingsMode;
    store: RoomStore;
    api: AlhalteApi;
    /** Target scene manifest ID (`scene` and local `tab-create` modes). */
    sceneManifestId: string;
    /** Target channel 16-hex address (`tab-edit` mode). */
    tabAddrHex?: string;
    /** Tab scope (`tab-create` mode). */
    tabScope?: 'local' | 'global';
    /** Whether the current user may edit permissions (scene mode). */
    canEditPermissions?: boolean;
    /** Whether the current user may rename (scene mode). */
    canRename?: boolean;
    onClose?: () => void;
  }

  type ContentPermPreset = 'owner' | 'read_write' | 'read_only' | 'none';
  type ContentPermDisplay = ContentPermPreset | 'inherit_default';

  const PRESET_BITS: Record<ContentPermPreset, number> = {
    owner: PERM_ALL,
    read_write: PERM_READ_WRITE,
    read_only: PERM_READ,
    none: PERM_NONE,
  };

  const PRESET_LABELS: Record<ContentPermDisplay, string> = {
    owner: '管理者',
    read_write: '参加',
    read_only: '閲覧のみ',
    none: '非公開',
    inherit_default: 'デフォルト',
  };

  const DEFAULT_TARGET = '__default__';

  function bitsToPreset(bits: number): ContentPermPreset {
    if ((bits & PERM_OWNERSHIP) !== 0) return 'owner';
    if ((bits & PERM_READ) !== 0 && (bits & PERM_WRITE) !== 0) return 'read_write';
    if ((bits & PERM_READ) !== 0) return 'read_only';
    return 'none';
  }

  function cloneAuthMap(src: AuthMap): AuthMap {
    return {
      default: src.default & PERM_ALL,
      users: { ...src.users },
    };
  }

  function extractEffectiveSceneAuth(
    manifest: ParsedManifest | undefined,
    isLobby: boolean,
  ): AuthMap {
    if (!manifest) return { default: PERM_READ_WRITE, users: {} };
    const tabletopAuth = manifest.states.find(
      (s) => s.binding === BINDING_SCENE_TABLETOP,
    )?.auth;
    if (isLobby) {
      return cloneAuthMap(tabletopAuth ?? { default: PERM_READ_WRITE, users: {} });
    }
    const metaAuth = manifest.metaAuth;
    if (!metaAuth) {
      return cloneAuthMap(tabletopAuth ?? { default: PERM_READ_WRITE, users: {} });
    }
    if (!tabletopAuth) {
      return cloneAuthMap(metaAuth);
    }

    const defaultBits =
      (metaAuth.default & PERM_OWNERSHIP) !== 0
        ? PERM_ALL
        : tabletopAuth.default & PERM_ALL;

    const uids = new Set<string>([
      ...Object.keys(metaAuth.users),
      ...Object.keys(tabletopAuth.users),
    ]);
    const users: Record<string, number> = {};
    for (const uid of uids) {
      const mBits = metaAuth.users[uid];
      const tBits = tabletopAuth.users[uid];
      if (mBits !== undefined && (mBits & PERM_OWNERSHIP) !== 0) {
        users[uid] = PERM_ALL;
      } else if (tBits !== undefined) {
        users[uid] = tBits & PERM_ALL;
      } else if (mBits !== undefined) {
        users[uid] = mBits & PERM_ALL;
      }
    }
    return { default: defaultBits, users };
  }

  function serializeAuthForCompare(auth: AuthMap): string {
    const sortedUsers = Object.keys(auth.users)
      .sort()
      .map((uid) => `${uid}:${auth.users[uid] & PERM_ALL}`);
    return `${auth.default & PERM_ALL}|${sortedUsers.join(',')}`;
  }

  let {
    open = $bindable(false),
    mode,
    store,
    api,
    sceneManifestId,
    tabAddrHex = '',
    tabScope = 'local',
    canEditPermissions = true,
    canRename = true,
    onClose,
  }: Props = $props();

  let busy = $state(false);
  let errorMessage = $state<string | null>(null);

  let activeTarget = $state<string | null>(null);
  let roleMenuAnchor = $state<HTMLElement | undefined>(undefined);
  let roleMenuOpen = $state(false);
  let addUserDialogOpen = $state(false);

  // Local draft state flushed atomically on "確定" / "作成"
  let draftName = $state('');
  let initialName = $state('');
  let draftAuth = $state<AuthMap>({ default: PERM_READ_WRITE, users: {} });
  let initialAuthSignature = $state('');
  let loadedForKey = $state<string | null>(null);

  const normSceneId = $derived(formatManifestId(sceneManifestId));
  const isLobby = $derived(normSceneId === ROOT_MANIFEST_ID);
  const sceneView = $derived(store.scenes.find((s) => s.manifestId === normSceneId));
  const sceneManifest = $derived(store.manifests.find((m) => m.manifestId === normSceneId));

  const parsedTabAddr = $derived(tabAddrHex ? parseAddress64(tabAddrHex) : null);
  const tabManifest = $derived(
    parsedTabAddr ? store.manifests.find((m) => m.manifestId === parsedTabAddr.manifestId) : undefined,
  );
  const tabResource = $derived(
    tabManifest && parsedTabAddr
      ? tabManifest.channels.find((c) => c.ptr === parsedTabAddr.localId)
      : undefined,
  );
  const tabCurrentName = $derived.by(() => {
    if (!tabResource) return '';
    if (tabResource.binding.startsWith(BINDING_LOBBY_LOG_PREFIX)) {
      return tabResource.binding.slice(BINDING_LOBBY_LOG_PREFIX.length);
    }
    if (tabResource.binding.startsWith(BINDING_SCENE_LOG_PREFIX)) {
      return tabResource.binding.slice(BINDING_SCENE_LOG_PREFIX.length);
    }
    return tabResource.binding;
  });

  const requiresExplicitOwner = $derived(mode === 'scene' && !isLobby);
  const allowNameEdit = $derived(mode === 'scene' ? canRename : true);
  const allowPermissionEdit = $derived(mode === 'scene' ? canEditPermissions : true);

  const serverInitialState = $derived.by<{ name: string; auth: AuthMap }>(() => {
    if (mode === 'scene') {
      return {
        name: sceneView?.name ?? '',
        auth: extractEffectiveSceneAuth(sceneManifest, isLobby),
      };
    }
    if (mode === 'tab-edit') {
      return {
        name: tabCurrentName,
        auth: cloneAuthMap(tabResource?.auth ?? { default: PERM_READ_WRITE, users: {} }),
      };
    }
    const uid = store.currentUserId?.toLowerCase();
    return {
      name: '',
      auth: {
        default: PERM_READ_WRITE,
        users: uid ? { [uid]: PERM_ALL } : {},
      },
    };
  });

  $effect(() => {
    if (!open) {
      loadedForKey = null;
      roleMenuOpen = false;
      addUserDialogOpen = false;
      return;
    }
    const key =
      mode === 'scene'
        ? `scene:${normSceneId}:${sceneManifest?.manifestId ?? ''}`
        : mode === 'tab-edit'
          ? `tab-edit:${tabAddrHex.toLowerCase()}`
          : `tab-create:${tabScope}:${normSceneId}`;
    if (loadedForKey !== key) {
      loadedForKey = key;
      const snap = serverInitialState;
      draftName = snap.name;
      initialName = snap.name;
      draftAuth = cloneAuthMap(snap.auth);
      initialAuthSignature = serializeAuthForCompare(snap.auth);
      errorMessage = null;
      void store.refreshRoomMembers?.();
    }
  });

  const defaultPreset = $derived(bitsToPreset(draftAuth.default));
  const isNameDirty = $derived(draftName.trim() !== initialName.trim());
  const isAuthDirty = $derived(serializeAuthForCompare(draftAuth) !== initialAuthSignature);
  const canConfirm = $derived.by(() => {
    if (busy) return false;
    if (mode === 'tab-create') return draftName.trim().length > 0;
    if (mode === 'tab-edit') return draftName.trim().length > 0 && (isNameDirty || isAuthDirty);
    return (allowNameEdit && isNameDirty) || (allowPermissionEdit && isAuthDirty);
  });

  const userEntries = $derived.by(() => {
    const uids = new Set<string>([
      ...Object.keys(draftAuth.users),
      ...(store.roomMembers ?? []).map((m) => m.user_id.toLowerCase()),
    ]);
    return [...uids].sort().map((uid) => {
      const hasOverride = uid in draftAuth.users;
      const bits = draftAuth.users[uid] ?? draftAuth.default;
      const preset: ContentPermDisplay = hasOverride ? bitsToPreset(bits) : 'inherit_default';
      const isOwner = hasOverride && (bits & PERM_OWNERSHIP) !== 0;
      const profile = store.userProfiles[uid];
      return {
        userId: uid,
        bits,
        hasOverride,
        preset,
        isOwner,
        profile,
      };
    });
  });

  const explicitOwnerCount = $derived(userEntries.filter((u) => u.isOwner).length);

  const modalHeadline = $derived.by(() => {
    if (mode === 'scene') return 'シーン設定';
    if (mode === 'tab-edit') return 'タブ設定';
    return tabScope === 'global' ? 'グローバルタブを作成' : 'ローカルタブを作成';
  });

  const nameFieldLabel = $derived(mode === 'scene' ? 'シーン名' : 'タブ名');
  const nameFieldPlaceholder = $derived(
    mode === 'scene' ? 'シーン名（空欄で無題）' : '例: 雑談',
  );
  const confirmLabel = $derived(mode === 'tab-create' ? '作成' : '確定');

  $effect(() => {
    if (!open) return;
    void store.resolveUserProfiles(userEntries.map((u) => u.userId));
  });

  function openRoleMenu(target: string, anchorEl: HTMLElement): void {
    activeTarget = target;
    roleMenuAnchor = anchorEl;
    roleMenuOpen = true;
  }

  function handleSelectPreset(preset: ContentPermPreset): void {
    roleMenuOpen = false;
    if (!activeTarget) return;
    errorMessage = null;

    const bits = PRESET_BITS[preset];
    if (activeTarget === DEFAULT_TARGET) {
      const nextUsers = { ...draftAuth.users };
      if (requiresExplicitOwner) {
        const hasAnyOwner = Object.values(nextUsers).some((v) => (v & PERM_OWNERSHIP) !== 0);
        if (!hasAnyOwner && store.currentUserId) {
          nextUsers[store.currentUserId.toLowerCase()] = PERM_ALL;
        }
      }
      draftAuth = { default: bits, users: nextUsers };
      return;
    }

    const uid = activeTarget;
    const target = userEntries.find((u) => u.userId === uid);
    if (requiresExplicitOwner && target?.isOwner && preset !== 'owner' && explicitOwnerCount <= 1) {
      errorMessage = 'シーンの管理者を0人にすることはできません';
      return;
    }
    draftAuth = {
      default: draftAuth.default,
      users: { ...draftAuth.users, [uid]: bits },
    };
  }

  function handleResetUserToDefault(userId: string): void {
    roleMenuOpen = false;
    errorMessage = null;
    const target = userEntries.find((u) => u.userId === userId);
    if (requiresExplicitOwner && target?.isOwner && explicitOwnerCount <= 1) {
      errorMessage = '最後のシーン管理者の個別設定は解除できません';
      return;
    }
    const nextUsers = { ...draftAuth.users };
    delete nextUsers[userId];
    draftAuth = { default: draftAuth.default, users: nextUsers };
  }

  const activePreset = $derived.by<ContentPermDisplay | null>(() => {
    if (!activeTarget) return null;
    if (activeTarget === DEFAULT_TARGET) return defaultPreset;
    return userEntries.find((u) => u.userId === activeTarget)?.preset ?? null;
  });

  function confirmAddUser(profile: UserProfile): void {
    store.rememberUserProfile(profile);
    const uid = profile.user_id.toLowerCase();
    errorMessage = null;
    draftAuth = {
      default: draftAuth.default,
      users: { ...draftAuth.users, [uid]: PERM_READ_WRITE },
    };
  }

  function handleCancel(): void {
    if (busy) return;
    open = false;
    onClose?.();
  }

  async function handleConfirm(): Promise<void> {
    if (!canConfirm) return;

    const trimmedName = draftName.trim();
    if (mode !== 'scene' && !trimmedName) {
      errorMessage = 'タブ名を入力してください';
      return;
    }

    const payload = cloneAuthMap(draftAuth);
    if (requiresExplicitOwner && allowPermissionEdit && isAuthDirty) {
      const hasAnyOwner =
        (payload.default & PERM_OWNERSHIP) !== 0 ||
        Object.values(payload.users).some((v) => (v & PERM_OWNERSHIP) !== 0);
      if (!hasAnyOwner) {
        if (store.currentUserId) {
          payload.users[store.currentUserId.toLowerCase()] = PERM_ALL;
        } else {
          errorMessage = 'シーンの管理者を0人にすることはできません';
          return;
        }
      }
    }

    busy = true;
    errorMessage = null;
    try {
      if (mode === 'scene') {
        if (allowNameEdit && isNameDirty) {
          await store.renameScene(normSceneId, trimmedName);
        }
        if (allowPermissionEdit && isAuthDirty) {
          await store.updateSceneAuth(normSceneId, payload);
        }
      } else if (mode === 'tab-edit') {
        await store.updateTabSettings(tabAddrHex, {
          ...(isNameDirty ? { name: trimmedName } : {}),
          ...(isAuthDirty ? { auth: payload } : {}),
        });
      } else {
        const targetSceneId = tabScope === 'global' ? null : normSceneId;
        const addr = await store.createTab(targetSceneId, trimmedName, { auth: payload });
        await store.setActiveTab(addr);
      }
      open = false;
      onClose?.();
    } catch (err) {
      errorMessage =
        err instanceof Error
          ? err.message
          : mode === 'scene'
            ? 'シーン設定の保存に失敗しました'
            : mode === 'tab-edit'
              ? 'タブ設定の保存に失敗しました'
              : 'タブの作成に失敗しました';
    } finally {
      busy = false;
    }
  }
</script>

<Dialog
  bind:open
  headline={modalHeadline}
  divider
  closedby={busy ? 'none' : 'any'}
  class="resource-settings-dialog"
  onclose={() => onClose?.()}
>
  <div class="settings-body">
    {#if busy}
      <LinearProgress indeterminate />
    {/if}

    {#if errorMessage}
      <div class="error-banner" role="alert">
        <Icon>error</Icon>
        <span>{errorMessage}</span>
      </div>
    {/if}

    <TextField
      variant="outlined"
      label={nameFieldLabel}
      placeholder={nameFieldPlaceholder}
      bind:value={draftName}
      disabled={busy || !allowNameEdit}
      class="name-input"
    />

    {#if allowPermissionEdit}
      {#if mode === 'scene' && isLobby}
        <p class="scope-note">
          ロビーの盤面・シーンタブの権限を設定します（部屋全体の権限は「部屋設定」から変更できます）。
        </p>
      {/if}

      <div class="section-header-inline">
        <h3 class="section-title">アクセス権限</h3>
        <Button
          type="button"
          variant="tonal"
          disabled={busy}
          onclick={() => (addUserDialogOpen = true)}
        >
          {#snippet start()}<Icon>person_add</Icon>{/snippet}
          ユーザの追加
        </Button>
      </div>

      <List class="m3e-segmented-list">
        <!-- Virtual default row (no delete icon) -->
        <ListItem>
          {#snippet avatar()}
            <span class="default-role-avatar" aria-hidden="true">
              <Icon>public</Icon>
            </span>
          {/snippet}
          デフォルト
          {#snippet supportingText()}
            個別設定がないユーザの権限
          {/snippet}
          {#snippet end()}
            <div class="user-row-actions">
              <Button
                type="button"
                variant="outlined"
                size="s"
                disabled={busy}
                onclick={(e) => openRoleMenu(DEFAULT_TARGET, e.currentTarget as HTMLElement)}
              >
                {PRESET_LABELS[defaultPreset]}
                {#snippet end()}<Icon>arrow_drop_down</Icon>{/snippet}
              </Button>
            </div>
          {/snippet}
        </ListItem>

        {#each userEntries as entry (entry.userId)}
          <ListItem>
            {#snippet avatar()}
              <span class="user-avatar-slot">
                <EntityAvatar
                  src={entry.profile?.icon ? api.downloadUrl(entry.profile.icon) : ''}
                  alt={entry.profile?.dispname || entry.profile?.username || entry.userId}
                />
              </span>
            {/snippet}
            {entry.profile?.dispname || entry.profile?.username || entry.userId}
            {#snippet supportingText()}
              {entry.profile?.username ? `@${entry.profile.username}` : entry.userId}
            {/snippet}
            {#snippet end()}
              <div class="user-row-actions">
                <Button
                  type="button"
                  variant="outlined"
                  size="s"
                  disabled={busy}
                  onclick={(e) => openRoleMenu(entry.userId, e.currentTarget as HTMLElement)}
                >
                  {PRESET_LABELS[entry.preset]}
                  {#snippet end()}<Icon>arrow_drop_down</Icon>{/snippet}
                </Button>
                {#if entry.hasOverride}
                  <IconButton
                    type="button"
                    variant="text"
                    aria-label="個別権限を解除"
                    disabled={busy || (requiresExplicitOwner && entry.isOwner && explicitOwnerCount <= 1)}
                    onclick={() => handleResetUserToDefault(entry.userId)}
                  >
                    <Icon>delete</Icon>
                  </IconButton>
                {/if}
              </div>
            {/snippet}
          </ListItem>
        {/each}
      </List>
    {/if}
  </div>

  {#snippet actions()}
    <Button type="button" variant="outlined" disabled={busy} onclick={handleCancel}>
      キャンセル
    </Button>
    <Button type="button" variant="filled" disabled={!canConfirm} onclick={handleConfirm}>
      {confirmLabel}
    </Button>
  {/snippet}

  <!-- Shared permission selector menu inside Dialog so showModal() does not mark it inert -->
  <AdaptiveMenu
    bind:open={roleMenuOpen}
    anchor={roleMenuAnchor}
    portrait={false}
    placement="bottom-end"
  >
    {#if activeTarget}
      {#if activeTarget !== DEFAULT_TARGET}
        <MenuItem
          role="menuitemradio"
          selected={activePreset === 'inherit_default'}
          onclick={() => activeTarget && handleResetUserToDefault(activeTarget)}
        >
          デフォルト
        </MenuItem>
        <Divider />
      {/if}
      <MenuItem
        role="menuitemradio"
        selected={activePreset === 'owner'}
        onclick={() => handleSelectPreset('owner')}
      >
        管理者
      </MenuItem>
      <MenuItem
        role="menuitemradio"
        selected={activePreset === 'read_write'}
        onclick={() => handleSelectPreset('read_write')}
      >
        参加
      </MenuItem>
      <MenuItem
        role="menuitemradio"
        selected={activePreset === 'read_only'}
        onclick={() => handleSelectPreset('read_only')}
      >
        閲覧のみ
      </MenuItem>
      <Divider />
      <MenuItem
        role="menuitemradio"
        selected={activePreset === 'none'}
        onclick={() => handleSelectPreset('none')}
      >
        非公開
      </MenuItem>
    {/if}
  </AdaptiveMenu>
</Dialog>

<!-- Nested Dialog: ユーザの追加 -->
<UserLookupDialog
  bind:open={addUserDialogOpen}
  {api}
  {busy}
  onConfirm={confirmAddUser}
/>

<style>
  :global(.resource-settings-dialog) {
    --np-dialog-container-width: 40rem;
  }

  .settings-body {
    display: flex;
    flex-direction: column;
    gap: 0.875rem;
    padding-block: 0.5rem;
  }

  :global(.name-input) {
    width: 100%;
  }

  .scope-note {
    margin: 0;
    font-size: 0.8125rem;
    color: var(--np-color-on-surface-variant);
    line-height: 1.45;
  }

  .section-header-inline {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    flex-wrap: wrap;
  }

  .section-title {
    margin: 0;
    font-size: 1rem;
    font-weight: 600;
    color: var(--np-color-on-surface);
  }

  .default-role-avatar {
    width: 2.5rem;
    height: 2.5rem;
    border-radius: var(--np-shape-corner-full);
    display: flex;
    align-items: center;
    justify-content: center;
    background: var(--np-color-secondary-container);
    color: var(--np-color-on-secondary-container);
  }

  .user-avatar-slot {
    width: 2.5rem;
    height: 2.5rem;
    border-radius: var(--np-shape-corner-full);
    display: inline-flex;
  }

  .user-row-actions {
    display: flex;
    align-items: center;
    gap: 0.25rem;
  }
</style>
