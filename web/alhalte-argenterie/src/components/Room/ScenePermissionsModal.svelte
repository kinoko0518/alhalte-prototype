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
  } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import type { AlhalteApi } from '../../lib/api';
  import {
    BINDING_SCENE_TABLETOP,
    PERM_ALL,
    PERM_NONE,
    PERM_OWNERSHIP,
    PERM_READ,
    PERM_READ_WRITE,
    PERM_WRITE,
    ROOT_MANIFEST_ID,
    formatManifestId,
  } from '../../lib/roomAuth';
  import type { RoomStore } from '../../lib/roomStore.svelte';
  import type { AuthMap, ParsedManifest, UserProfile } from '../../lib/types';
  import AdaptiveMenu from '../ui/AdaptiveMenu.svelte';
  import UserLookupDialog from './UserLookupDialog.svelte';

  interface Props {
    open?: boolean;
    store: RoomStore;
    api: AlhalteApi;
    sceneManifestId: string;
    onClose?: () => void;
  }

  type ScenePermPreset = 'owner' | 'read_write' | 'read_only' | 'none';
  type ScenePermDisplay = ScenePermPreset | 'scene_default';

  const PRESET_BITS: Record<ScenePermPreset, number> = {
    owner: PERM_ALL,
    read_write: PERM_READ_WRITE,
    read_only: PERM_READ,
    none: PERM_NONE,
  };

  const PRESET_LABELS: Record<ScenePermDisplay, string> = {
    owner: '管理者',
    read_write: '参加',
    read_only: '閲覧のみ',
    none: '非公開',
    scene_default: 'デフォルト',
  };

  const DEFAULT_TARGET = '__default__';

  function bitsToPreset(bits: number): ScenePermPreset {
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

  /**
   * Computes the effective scene permission map from a manifest.
   * For secret scenes created via splitScenes(), `[meta.auth]` may grant `PERM_READ`
   * while `tabletop` grants `PERM_READ_WRITE`, so we combine ownership from `meta.auth`
   * with read/write bits from `tabletop.auth`.
   */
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

  let { open = $bindable(false), store, api, sceneManifestId, onClose }: Props = $props();

  let busy = $state(false);
  let errorMessage = $state<string | null>(null);

  let activeTarget = $state<string | null>(null);
  let roleMenuAnchor = $state<HTMLElement | undefined>(undefined);
  let roleMenuOpen = $state(false);
  let addUserDialogOpen = $state(false);

  // Local draft state flushed atomically when the user clicks "確定"
  let draftAuth = $state<AuthMap>({ default: PERM_READ_WRITE, users: {} });
  let initialAuthSignature = $state('');
  let loadedForKey = $state<string | null>(null);

  const normSceneId = $derived(formatManifestId(sceneManifestId));
  const isLobby = $derived(normSceneId === ROOT_MANIFEST_ID);
  const sceneView = $derived(store.scenes.find((s) => s.manifestId === normSceneId));
  const sceneManifest = $derived(store.manifests.find((m) => m.manifestId === normSceneId));

  const serverAuthMap = $derived.by<AuthMap>(() =>
    extractEffectiveSceneAuth(sceneManifest, isLobby),
  );

  // Snapshot server auth into local draft whenever the modal opens or target scene changes
  $effect(() => {
    if (!open) {
      loadedForKey = null;
      roleMenuOpen = false;
      addUserDialogOpen = false;
      return;
    }
    const key = `${normSceneId}:${sceneManifest?.manifestId ?? ''}`;
    if (loadedForKey !== key) {
      loadedForKey = key;
      const snap = cloneAuthMap(serverAuthMap);
      draftAuth = snap;
      initialAuthSignature = serializeAuthForCompare(snap);
      errorMessage = null;
      void store.refreshRoomMembers?.();
    }
  });

  const defaultPreset = $derived(bitsToPreset(draftAuth.default));
  const isDirty = $derived(serializeAuthForCompare(draftAuth) !== initialAuthSignature);

  const userEntries = $derived.by(() => {
    const uids = new Set<string>([
      ...Object.keys(draftAuth.users),
      ...(store.roomMembers ?? []).map((m) => m.user_id.toLowerCase()),
    ]);
    return [...uids].sort().map((uid) => {
      const hasOverride = uid in draftAuth.users;
      const bits = draftAuth.users[uid] ?? draftAuth.default;
      const preset: ScenePermDisplay = hasOverride ? bitsToPreset(bits) : 'scene_default';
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
  const modalHeadline = $derived(
    sceneView?.name?.trim() ? `${sceneView.name.trim()} の権限設定` : 'シーンの権限設定',
  );

  $effect(() => {
    if (!open) return;
    void store.resolveUserProfiles(userEntries.map((u) => u.userId));
  });

  function openRoleMenu(target: string, anchorEl: HTMLElement): void {
    activeTarget = target;
    roleMenuAnchor = anchorEl;
    roleMenuOpen = true;
  }

  function handleSelectPreset(preset: ScenePermPreset): void {
    roleMenuOpen = false;
    if (!activeTarget) return;
    errorMessage = null;

    const bits = PRESET_BITS[preset];
    if (activeTarget === DEFAULT_TARGET) {
      const nextUsers = { ...draftAuth.users };
      if (!isLobby) {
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
    if (!isLobby && target?.isOwner && preset !== 'owner' && explicitOwnerCount <= 1) {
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
    if (!isLobby && target?.isOwner && explicitOwnerCount <= 1) {
      errorMessage = '最後のシーン管理者の個別設定は解除できません';
      return;
    }
    const nextUsers = { ...draftAuth.users };
    delete nextUsers[userId];
    draftAuth = { default: draftAuth.default, users: nextUsers };
  }

  const activePreset = $derived.by<ScenePermDisplay | null>(() => {
    if (!activeTarget) return null;
    if (activeTarget === DEFAULT_TARGET) return defaultPreset;
    return userEntries.find((u) => u.userId === activeTarget)?.preset ?? null;
  });

  function openAddUserDialog(): void {
    addUserDialogOpen = true;
  }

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
    if (busy) return;
    if (!isDirty) {
      open = false;
      onClose?.();
      return;
    }

    const payload = cloneAuthMap(draftAuth);
    if (!isLobby) {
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
      await store.updateSceneAuth(normSceneId, payload);
      open = false;
      onClose?.();
    } catch (err) {
      errorMessage = err instanceof Error ? err.message : 'シーン権限の更新に失敗しました';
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
  class="scene-permissions-dialog"
  onclose={() => onClose?.()}
>
  <div class="permissions-body">
    {#if busy}
      <LinearProgress indeterminate />
    {/if}

    {#if errorMessage}
      <div class="error-banner" role="alert">
        <Icon>error</Icon>
        <span>{errorMessage}</span>
      </div>
    {/if}

    {#if isLobby}
      <p class="lobby-note">
        ロビーの盤面・シーンタブの権限を設定します（部屋全体の権限は「部屋設定」から変更できます）。
      </p>
    {/if}

    <div class="section-header-inline">
      <h3 class="section-title">アクセス権限</h3>
      <Button type="button" variant="tonal" disabled={busy} onclick={openAddUserDialog}>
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
            {#if entry.profile?.icon}
              <img
                class="user-avatar-img"
                src={api.downloadUrl(entry.profile.icon)}
                alt={entry.profile.dispname}
              />
            {:else}
              <span class="user-avatar-fallback">
                {(entry.profile?.dispname || entry.profile?.username || entry.userId)
                  .slice(0, 1)
                  .toUpperCase()}
              </span>
            {/if}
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
                  disabled={busy || (!isLobby && entry.isOwner && explicitOwnerCount <= 1)}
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
  </div>

  {#snippet actions()}
    <Button type="button" variant="outlined" disabled={busy} onclick={handleCancel}>
      キャンセル
    </Button>
    <Button type="button" variant="filled" disabled={busy || !isDirty} onclick={handleConfirm}>
      確定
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
          selected={activePreset === 'scene_default'}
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
  :global(.scene-permissions-dialog) {
    --np-dialog-container-width: 40rem;
  }

  .permissions-body {
    display: flex;
    flex-direction: column;
    gap: 0.875rem;
    padding-block: 0.5rem;
  }

  .lobby-note {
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

  .user-avatar-img,
  .user-avatar-fallback {
    width: 2.5rem;
    height: 2.5rem;
    border-radius: var(--np-shape-corner-full);
    object-fit: cover;
    display: flex;
    align-items: center;
    justify-content: center;
    background: var(--np-color-primary-container);
    color: var(--np-color-on-primary-container);
    font-weight: 600;
  }

  .user-row-actions {
    display: flex;
    align-items: center;
    gap: 0.25rem;
  }
</style>
