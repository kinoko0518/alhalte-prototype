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
    OFFICIAL_JARGON_IDS,
    inspectCellarJargon,
    inspectOfficialJargon,
    isOfficialJargonId,
    type JargonScriptMeta,
    type OfficialJargonId,
  } from '../../lib/jargon';
  import {
    PERM_ALL,
    PERM_OWNERSHIP,
    PERM_READ_WRITE,
    POSTMASK_PASSTHROUGH,
    detectRolePreset,
    rolePresetToAuth,
  } from '../../lib/roomAuth';
  import type { RoomStore } from '../../lib/roomStore.svelte';
  import type { AuthMap, RoomRolePreset, UserProfile } from '../../lib/types';
  import AdaptiveMenu from '../ui/AdaptiveMenu.svelte';
  import UserLookupDialog from './UserLookupDialog.svelte';

  interface Props {
    open?: boolean;
    store: RoomStore;
    api: AlhalteApi;
    onClose?: () => void;
  }

  type JargonListItem =
    | { key: string; kind: 'preset'; id: OfficialJargonId }
    | { key: string; kind: 'custom'; tin: string; name?: string };

  const OFFICIAL_IDS: readonly OfficialJargonId[] = OFFICIAL_JARGON_IDS;

  const ROLE_LABELS: Record<RoomRolePreset | 'custom' | 'room_default', string> = {
    gm: 'GM',
    pl: 'PL',
    spectator: '観戦',
    omniscient: '神視点観戦',
    custom: 'カスタム',
    room_default: '部屋の既定',
  };

  const DEFAULT_ROLE_TARGET = '__default__';

  function cloneAuthMap(src: AuthMap): AuthMap {
    return { default: src.default, users: { ...src.users } };
  }

  function serializeAuthPair(rAuth: AuthMap, postmask: AuthMap): string {
    const rUsers = Object.keys(rAuth.users)
      .sort()
      .map((u) => `${u}:${rAuth.users[u]}`);
    const pUsers = Object.keys(postmask.users)
      .sort()
      .map((u) => `${u}:${postmask.users[u]}`);
    return `${rAuth.default}|${rUsers.join(',')}|${postmask.default}|${pUsers.join(',')}`;
  }

  let { open = $bindable(false), store, api, onClose }: Props = $props();

  let busy = $state(false);
  let errorMessage = $state<string | null>(null);

  // Unified role selector menu state ('__default__' or userId)
  let activeRoleTarget = $state<string | null>(null);
  let roleMenuAnchor = $state<HTMLElement | undefined>(undefined);
  let roleMenuOpen = $state(false);
  let addUserDialogOpen = $state(false);

  // Local draft state flushed atomically when the user clicks "確定"
  let draftRAuth = $state<AuthMap>({ default: PERM_READ_WRITE, users: {} });
  let draftPostmask = $state<AuthMap>({ default: POSTMASK_PASSTHROUGH, users: {} });
  let draftExtensions = $state<string[]>([]);
  let initialAuthSig = $state('');
  let initialExtSig = $state('');
  let loadedDraft = $state(false);

  // Jargon UI state
  let officialJargonAnchor = $state<HTMLElement | undefined>(undefined);
  let officialJargonMenuOpen = $state(false);
  let luauFileInput = $state<HTMLInputElement | undefined>(undefined);
  let customTinNames = $state<Record<string, string>>({});
  let jargonMetas = $state<Record<string, JargonScriptMeta>>({});
  let draggingJargonKey = $state<string | null>(null);

  const rootManifest = $derived(store.rootManifest);
  const serverRAuth = $derived<AuthMap>(
    rootManifest?.roomAuth ?? { default: PERM_READ_WRITE, users: {} },
  );
  const serverPostmask = $derived<AuthMap>(
    rootManifest?.postmask ?? { default: POSTMASK_PASSTHROUGH, users: {} },
  );

  // Snapshot server state into local draft each time the modal opens
  $effect(() => {
    if (!open) {
      loadedDraft = false;
      roleMenuOpen = false;
      officialJargonMenuOpen = false;
      addUserDialogOpen = false;
      return;
    }
    if (!loadedDraft) {
      loadedDraft = true;
      const rSnap = cloneAuthMap(serverRAuth);
      const pSnap = cloneAuthMap(serverPostmask);
      const extSnap = [...store.activeJargonExtensions];
      draftRAuth = rSnap;
      draftPostmask = pSnap;
      draftExtensions = extSnap;
      initialAuthSig = serializeAuthPair(rSnap, pSnap);
      initialExtSig = JSON.stringify(extSnap);
      errorMessage = null;
      void store.refreshRoomMembers?.();
    }
  });

  const isAuthDirty = $derived(
    serializeAuthPair(draftRAuth, draftPostmask) !== initialAuthSig,
  );
  const isExtDirty = $derived(JSON.stringify(draftExtensions) !== initialExtSig);
  const isDirty = $derived(isAuthDirty || isExtDirty);

  const defaultRolePreset = $derived(
    detectRolePreset(draftRAuth.default, draftPostmask.default),
  );

  const userPermissionEntries = $derived.by(() => {
    const uids = new Set<string>([
      ...Object.keys(draftRAuth.users),
      ...Object.keys(draftPostmask.users),
      ...(store.roomMembers ?? []).map((m) => m.user_id.toLowerCase()),
    ]);
    return [...uids].sort().map((uid) => {
      const hasOverride = uid in draftRAuth.users || uid in draftPostmask.users;
      const r = draftRAuth.users[uid] ?? draftRAuth.default;
      const p = draftPostmask.users[uid] ?? draftPostmask.default;
      const preset: RoomRolePreset | 'custom' | 'room_default' = hasOverride
        ? detectRolePreset(r, p)
        : 'room_default';
      const isOwner = hasOverride && (r & PERM_OWNERSHIP) !== 0;
      const profile = store.userProfiles[uid];
      return {
        userId: uid,
        rAuth: r,
        postmask: p,
        hasOverride,
        preset,
        isOwner,
        profile,
      };
    });
  });

  const ownerCount = $derived(userPermissionEntries.filter((u) => u.isOwner).length);

  const jargonItems = $derived.by<JargonListItem[]>(() =>
    draftExtensions.map((entry) =>
      isOfficialJargonId(entry)
        ? { key: `preset:${entry}`, kind: 'preset', id: entry }
        : {
            key: `custom:${entry}`,
            kind: 'custom',
            tin: entry,
            name: customTinNames[entry],
          },
    ),
  );

  $effect(() => {
    if (!open) return;
    void store.resolveUserProfiles(userPermissionEntries.map((u) => u.userId));
  });

  $effect(() => {
    if (!open) return;
    // Load self-introduced metadata (including SVG icons) for official presets & active custom scripts
    for (const id of OFFICIAL_IDS) {
      const key = `preset:${id}`;
      if (key in jargonMetas) continue;
      void inspectOfficialJargon(id)
        .then((meta) => {
          jargonMetas = { ...jargonMetas, [key]: meta };
        })
        .catch(() => {
          // Non-fatal; fallback to registry label & generic icon
        });
    }
    for (const item of jargonItems) {
      if (item.kind !== 'custom') continue;
      if (item.key in jargonMetas) continue;
      void inspectCellarJargon(item.tin, api, item.name)
        .then((meta) => {
          jargonMetas = { ...jargonMetas, [item.key]: meta };
        })
        .catch(() => {
          // Non-fatal
        });
    }
  });

  function openRoleMenu(target: string, anchorEl: HTMLElement): void {
    activeRoleTarget = target;
    roleMenuAnchor = anchorEl;
    roleMenuOpen = true;
  }

  function handleSelectDefaultRole(preset: RoomRolePreset): void {
    roleMenuOpen = false;
    errorMessage = null;
    const { rAuth, postmask } = rolePresetToAuth(preset);
    const nextRUsers = { ...draftRAuth.users };
    const nextPUsers = { ...draftPostmask.users };
    // Ensure at least one room owner exists
    const anyOwner = Object.values(nextRUsers).some((v) => (v & PERM_OWNERSHIP) !== 0);
    if (!anyOwner && store.currentUserId) {
      const me = store.currentUserId.toLowerCase();
      nextRUsers[me] = PERM_ALL;
      nextPUsers[me] = rolePresetToAuth('gm').postmask;
    }
    draftRAuth = { default: rAuth, users: nextRUsers };
    draftPostmask = { default: postmask, users: nextPUsers };
  }

  function handleSetUserRole(userId: string, preset: RoomRolePreset): void {
    roleMenuOpen = false;
    errorMessage = null;
    const target = userPermissionEntries.find((u) => u.userId === userId);
    if (target?.isOwner && preset !== 'gm' && ownerCount <= 1) {
      errorMessage = '部屋のオーナー権限（GM）を0人にすることはできません';
      return;
    }
    const { rAuth, postmask } = rolePresetToAuth(preset);
    draftRAuth = {
      default: draftRAuth.default,
      users: { ...draftRAuth.users, [userId]: rAuth },
    };
    draftPostmask = {
      default: draftPostmask.default,
      users: { ...draftPostmask.users, [userId]: postmask },
    };
  }

  function handleRemoveUser(userId: string): void {
    roleMenuOpen = false;
    errorMessage = null;
    const target = userPermissionEntries.find((u) => u.userId === userId);
    if (target?.isOwner && ownerCount <= 1) {
      errorMessage = '最後のオーナーを権限一覧から削除することはできません';
      return;
    }
    const nextRUsers = { ...draftRAuth.users };
    const nextPUsers = { ...draftPostmask.users };
    delete nextRUsers[userId];
    delete nextPUsers[userId];
    draftRAuth = { default: draftRAuth.default, users: nextRUsers };
    draftPostmask = { default: draftPostmask.default, users: nextPUsers };
  }

  function handleSelectRole(preset: RoomRolePreset | 'room_default'): void {
    if (!activeRoleTarget) return;
    if (activeRoleTarget === DEFAULT_ROLE_TARGET) {
      if (preset === 'room_default') return;
      handleSelectDefaultRole(preset);
    } else if (preset === 'room_default') {
      handleRemoveUser(activeRoleTarget);
    } else {
      handleSetUserRole(activeRoleTarget, preset);
    }
  }

  const activeRolePreset = $derived.by<RoomRolePreset | 'custom' | 'room_default' | null>(() => {
    if (!activeRoleTarget) return null;
    if (activeRoleTarget === DEFAULT_ROLE_TARGET) return defaultRolePreset;
    return userPermissionEntries.find((u) => u.userId === activeRoleTarget)?.preset ?? null;
  });

  function openAddUserDialog(): void {
    addUserDialogOpen = true;
  }

  function confirmAddUser(profile: UserProfile): void {
    store.rememberUserProfile(profile);
    const uid = profile.user_id.toLowerCase();
    const { rAuth, postmask } = rolePresetToAuth('pl');
    errorMessage = null;
    draftRAuth = {
      default: draftRAuth.default,
      users: { ...draftRAuth.users, [uid]: rAuth },
    };
    draftPostmask = {
      default: draftPostmask.default,
      users: { ...draftPostmask.users, [uid]: postmask },
    };
  }

  function handleAddOfficialJargon(id: OfficialJargonId): void {
    officialJargonMenuOpen = false;
    if (draftExtensions.includes(id)) return;
    draftExtensions = [...draftExtensions, id];
  }

  function handleDeleteJargon(index: number): void {
    const copy = [...draftExtensions];
    copy.splice(index, 1);
    draftExtensions = copy;
  }

  function handleDropJargon(targetIndex: number): void {
    if (!draggingJargonKey) return;
    const fromIndex = jargonItems.findIndex((i) => i.key === draggingJargonKey);
    draggingJargonKey = null;
    if (fromIndex === -1 || fromIndex === targetIndex) return;
    const copy = [...draftExtensions];
    const [moved] = copy.splice(fromIndex, 1);
    copy.splice(targetIndex, 0, moved);
    draftExtensions = copy;
  }

  async function handleLuauFileUpload(event: Event): Promise<void> {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;

    busy = true;
    errorMessage = null;
    try {
      const bytes = new Uint8Array(await file.arrayBuffer());
      const res = await api.store(bytes);
      customTinNames = {
        ...customTinNames,
        [res.tin_id]: file.name,
      };
      if (!draftExtensions.includes(res.tin_id)) {
        draftExtensions = [...draftExtensions, res.tin_id];
      }
    } catch (err) {
      errorMessage =
        err instanceof Error ? err.message : 'Luau スクリプトのアップロードに失敗しました';
    } finally {
      input.value = '';
      busy = false;
    }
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

    busy = true;
    errorMessage = null;
    try {
      if (isAuthDirty) {
        const nextRAuth = cloneAuthMap(draftRAuth);
        const nextPostmask = cloneAuthMap(draftPostmask);
        const hasAnyOwner =
          (nextRAuth.default & PERM_OWNERSHIP) !== 0 ||
          Object.values(nextRAuth.users).some((v) => (v & PERM_OWNERSHIP) !== 0);
        if (!hasAnyOwner) {
          if (store.currentUserId) {
            const me = store.currentUserId.toLowerCase();
            nextRAuth.users[me] = PERM_ALL;
            nextPostmask.users[me] = rolePresetToAuth('gm').postmask;
          } else {
            errorMessage = '部屋のオーナー権限（GM）を0人にすることはできません';
            return;
          }
        }
        await store.updateRoomAuth({ rAuth: nextRAuth, postmask: nextPostmask });
      }
      if (isExtDirty) {
        await store.setRoomJargonExtensions([...draftExtensions]);
      }
      open = false;
      onClose?.();
    } catch (err) {
      errorMessage = err instanceof Error ? err.message : '部屋設定の保存に失敗しました';
    } finally {
      busy = false;
    }
  }
</script>

<Dialog
  bind:open
  headline="部屋設定"
  divider
  closedby={busy ? 'none' : 'any'}
  class="room-settings-dialog"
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

    <!-- 1. 権限（デフォルトを仮想ユーザとして統合） -->
    <section class="settings-section">
      <div class="section-header-inline">
        <h3 class="section-title">権限</h3>
        <Button type="button" variant="tonal" disabled={busy} onclick={openAddUserDialog}>
          {#snippet start()}<Icon>person_add</Icon>{/snippet}
          ユーザの追加
        </Button>
      </div>

      <List class="m3e-segmented-list">
        <!-- Virtual default user row (no delete icon) -->
        <ListItem>
          {#snippet avatar()}
            <span class="default-role-avatar" aria-hidden="true">
              <Icon>public</Icon>
            </span>
          {/snippet}
          デフォルト
          {#snippet supportingText()}
            既定の権限
          {/snippet}
          {#snippet end()}
            <div class="user-row-actions">
              <Button
                type="button"
                variant="outlined"
                size="s"
                disabled={busy}
                onclick={(e) => openRoleMenu(DEFAULT_ROLE_TARGET, e.currentTarget as HTMLElement)}
              >
                {ROLE_LABELS[defaultRolePreset]}
                {#snippet end()}<Icon>arrow_drop_down</Icon>{/snippet}
              </Button>
            </div>
          {/snippet}
        </ListItem>

        {#each userPermissionEntries as entry (entry.userId)}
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
                  {ROLE_LABELS[entry.preset]}
                  {#snippet end()}<Icon>arrow_drop_down</Icon>{/snippet}
                </Button>
                <IconButton
                  type="button"
                  variant="text"
                  aria-label="部屋の既定に戻す"
                  disabled={busy || !entry.hasOverride || (entry.isOwner && ownerCount <= 1)}
                  onclick={() => handleRemoveUser(entry.userId)}
                >
                  <Icon>delete</Icon>
                </IconButton>
              </div>
            {/snippet}
          </ListItem>
        {/each}
      </List>
    </section>

    <Divider />

    <!-- 2. Jargon -->
    <section class="settings-section">
      <div class="section-header-inline">
        <div>
          <h3 class="section-title">Jargon</h3>
          <span class="section-subtitle">上から順にチャット評価パイプラインへ適用されます</span>
        </div>
        <div class="jargon-add-actions">
          <Button
            type="button"
            variant="tonal"
            bind:element={officialJargonAnchor}
            disabled={busy}
            onclick={() => {
              officialJargonMenuOpen = !officialJargonMenuOpen;
            }}
          >
            {#snippet start()}<Icon>add</Icon>{/snippet}
            公式 Jargon を追加
          </Button>
          <input
            bind:this={luauFileInput}
            type="file"
            accept=".luau,.lua,text/plain"
            class="hidden-file-input"
            onchange={handleLuauFileUpload}
          />
          <Button
            type="button"
            variant="outlined"
            disabled={busy}
            onclick={() => luauFileInput?.click()}
          >
            {#snippet start()}<Icon>upload_file</Icon>{/snippet}
            .luau を追加
          </Button>
        </div>
      </div>

      <AdaptiveMenu
        bind:open={officialJargonMenuOpen}
        anchor={officialJargonAnchor}
        portrait={false}
        placement="top-start"
      >
        {#each OFFICIAL_IDS as id (id)}
          {@const meta = jargonMetas[`preset:${id}`]}
          {@const alreadyAdded = jargonItems.some(
            (item) => item.kind === 'preset' && item.id === id,
          )}
          <MenuItem disabled={alreadyAdded} onclick={() => handleAddOfficialJargon(id)}>
            {#snippet start()}
              {#if meta?.iconUrl}
                <img class="jargon-menu-icon" src={meta.iconUrl} alt="" />
              {:else}
                <Icon>extension</Icon>
              {/if}
            {/snippet}
            {meta?.label ?? id}
          </MenuItem>
        {/each}
      </AdaptiveMenu>

      {#if jargonItems.length === 0}
        <p class="empty-note">有効な Jargon スクリプトはありません。</p>
      {:else}
        <List class="m3e-segmented-list">
          {#each jargonItems as item, idx (item.key)}
            {@const meta = jargonMetas[item.key]}
            <ListItem
              class="jargon-drag-item"
              draggable={true}
              ondragstart={() => (draggingJargonKey = item.key)}
              ondragover={(e) => e.preventDefault()}
              ondrop={(e) => {
                e.preventDefault();
                handleDropJargon(idx);
              }}
            >
              {#snippet start()}
                <div class="jargon-leading-group">
                  <span class="jargon-drag-handle" aria-hidden="true">
                    <Icon>drag_indicator</Icon>
                  </span>
                  <span class="jargon-icon-badge" aria-hidden="true">
                    {#if meta?.iconUrl}
                      <img class="jargon-icon-img" src={meta.iconUrl} alt="" />
                    {:else}
                      <Icon>extension</Icon>
                    {/if}
                  </span>
                </div>
              {/snippet}
              {#if item.kind === 'preset'}
                {meta?.label ?? item.id}
              {:else}
                {meta?.label ??
                  item.name ??
                  meta?.name ??
                  `カスタム Jargon (${item.tin.slice(0, 10)}...)`}
              {/if}
              {#snippet supportingText()}
                {#if item.kind === 'preset'}
                  {meta?.description ?? ''}
                {:else}
                  {meta?.description ?? `tin: ${item.tin}`}
                {/if}
              {/snippet}
              {#snippet end()}
                <IconButton
                  type="button"
                  variant="text"
                  size="s"
                  aria-label="削除"
                  disabled={busy}
                  onclick={() => handleDeleteJargon(idx)}
                >
                  <Icon>delete</Icon>
                </IconButton>
              {/snippet}
            </ListItem>
          {/each}
        </List>
      {/if}
    </section>
  </div>

  {#snippet actions()}
    <Button type="button" variant="outlined" disabled={busy} onclick={handleCancel}>
      キャンセル
    </Button>
    <Button type="button" variant="filled" disabled={busy || !isDirty} onclick={handleConfirm}>
      確定
    </Button>
  {/snippet}

  <!-- Shared role selector menu inside Dialog so showModal() does not mark it inert -->
  <AdaptiveMenu
    bind:open={roleMenuOpen}
    anchor={roleMenuAnchor}
    portrait={false}
    placement="bottom-end"
  >
    {#if activeRoleTarget}
      {#if activeRoleTarget !== DEFAULT_ROLE_TARGET}
        <MenuItem
          role="menuitemradio"
          selected={activeRolePreset === 'room_default'}
          onclick={() => handleSelectRole('room_default')}
        >
          部屋の既定
        </MenuItem>
        <Divider />
      {/if}
      <MenuItem
        role="menuitemradio"
        selected={activeRolePreset === 'gm'}
        onclick={() => handleSelectRole('gm')}
      >
        GM
      </MenuItem>
      <MenuItem
        role="menuitemradio"
        selected={activeRolePreset === 'pl'}
        onclick={() => handleSelectRole('pl')}
      >
        PL
      </MenuItem>
      <Divider />
      <MenuItem
        role="menuitemradio"
        selected={activeRolePreset === 'spectator'}
        onclick={() => handleSelectRole('spectator')}
      >
        観戦
      </MenuItem>
      <MenuItem
        role="menuitemradio"
        selected={activeRolePreset === 'omniscient'}
        onclick={() => handleSelectRole('omniscient')}
      >
        神視点観戦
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
  :global(.room-settings-dialog) {
    --np-dialog-container-width: 44rem;
  }

  .settings-body {
    display: flex;
    flex-direction: column;
    gap: 1.25rem;
    padding-block: 0.5rem;
  }

  .settings-section {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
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

  .section-subtitle,
  .empty-note {
    margin: 0;
    font-size: 0.8125rem;
    color: var(--np-color-on-surface-variant);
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

  .user-row-actions,
  .jargon-add-actions {
    display: flex;
    align-items: center;
    gap: 0.25rem;
    flex-wrap: wrap;
  }

  :global(.jargon-drag-item) {
    cursor: grab;
  }

  :global(.jargon-drag-item:active) {
    cursor: grabbing;
  }

  .jargon-leading-group {
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }

  .jargon-drag-handle {
    display: inline-flex;
    align-items: center;
    color: var(--np-color-on-surface-variant);
    opacity: 0.7;
  }

  .jargon-icon-badge {
    width: 2.25rem;
    height: 2.25rem;
    border-radius: var(--np-shape-corner-medium);
    background: var(--np-color-surface-container-highest);
    color: var(--np-color-on-surface-variant);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex: none;
  }

  .jargon-icon-img {
    width: 1.375rem;
    height: 1.375rem;
    object-fit: contain;
    display: block;
  }

  .jargon-menu-icon {
    width: 1.25rem;
    height: 1.25rem;
    object-fit: contain;
    display: block;
  }
</style>
