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
  import { AlhalteApiError, type AlhalteApi } from '../../lib/api';
  import {
    OFFICIAL_JARGON_PRESETS,
    inspectCellarJargon,
    inspectOfficialJargon,
    type JargonScriptMeta,
    type OfficialJargonId,
  } from '../../lib/jargon';
  import {
    BINDING_LOBBY_ROOMDATA,
    PERM_ALL,
    PERM_OWNERSHIP,
    PERM_READ_WRITE,
    POSTMASK_PASSTHROUGH,
    detectRolePreset,
    rolePresetValues,
    type RoomStore,
  } from '../../lib/roomStore.svelte';
  import type { AuthMap, RoomRolePreset, UserProfile } from '../../lib/types';
  import AdaptiveMenu from '../ui/AdaptiveMenu.svelte';

  interface Props {
    open?: boolean;
    store: RoomStore;
    api: AlhalteApi;
    onClose?: () => void;
  }

  type JargonListItem =
    | { key: string; kind: 'preset'; id: OfficialJargonId }
    | { key: string; kind: 'custom'; tin: string; name?: string };

  const OFFICIAL_IDS: OfficialJargonId[] = ['coc6', 'coc7', 'emoklore', 'cccl', 'aozora'];

  const ROLE_LABELS: Record<RoomRolePreset | 'custom', string> = {
    gm: 'GM',
    pl: 'PL',
    spectator: '観戦',
    omniscient: '神視点観戦',
    custom: 'カスタム',
  };

  const DEFAULT_ROLE_TARGET = '__default__';

  let { open = $bindable(false), store, api, onClose }: Props = $props();

  let busy = $state(false);
  let errorMessage = $state<string | null>(null);

  // Unified role selector menu state ('__default__' or userId)
  let activeRoleTarget = $state<string | null>(null);
  let roleMenuAnchor = $state<HTMLElement | undefined>(undefined);
  let roleMenuOpen = $state(false);
  let resolvedUsers = $state<Record<string, UserProfile>>({});

  // Add user nested dialog state
  let addUserDialogOpen = $state(false);
  let lookupUsername = $state('');
  let lookupLoading = $state(false);
  let lookupResult = $state<UserProfile | null>(null);
  let lookupError = $state<string | null>(null);
  let lookupDebounceTimer: ReturnType<typeof setTimeout> | null = null;

  // Jargon state
  let officialJargonAnchor = $state<HTMLElement | undefined>(undefined);
  let officialJargonMenuOpen = $state(false);
  let luauFileInput = $state<HTMLInputElement | undefined>(undefined);
  let customTinNames = $state<Record<string, string>>({});
  let jargonMetas = $state<Record<string, JargonScriptMeta>>({});
  let draggingJargonKey = $state<string | null>(null);

  const rootManifest = $derived(store.rootManifest);
  const rAuthMap = $derived<AuthMap>(
    rootManifest?.roomAuth ?? { default: PERM_READ_WRITE, users: {} },
  );
  const postmaskMap = $derived<AuthMap>(
    rootManifest?.postmask ?? { default: POSTMASK_PASSTHROUGH, users: {} },
  );

  const defaultRolePreset = $derived(
    detectRolePreset(rAuthMap.default, postmaskMap.default),
  );

  const userPermissionEntries = $derived.by(() => {
    const uids = new Set<string>([
      ...Object.keys(rAuthMap.users),
      ...Object.keys(postmaskMap.users),
    ]);
    return [...uids]
      .sort()
      .map((uid) => {
        const r = rAuthMap.users[uid] ?? rAuthMap.default;
        const p = postmaskMap.users[uid] ?? postmaskMap.default;
        const preset = detectRolePreset(r, p);
        const isOwner = (r & PERM_OWNERSHIP) !== 0;
        const profile = store.userProfiles[uid] ?? resolvedUsers[uid];
        return {
          userId: uid,
          rAuth: r,
          postmask: p,
          preset,
          isOwner,
          profile,
        };
      });
  });

  const ownerCount = $derived(
    userPermissionEntries.filter((u) => u.isOwner).length,
  );

  const lobbyRoomDataAddr = $derived(
    rootManifest?.states.find((s) => s.binding === BINDING_LOBBY_ROOMDATA)?.addrHex ?? '',
  );

  const jargonItems = $derived.by<JargonListItem[]>(() => {
    const extRaw = store.roomData.extensions;
    if (typeof extRaw === 'string' && extRaw.trim().startsWith('[')) {
      try {
        const parsed = JSON.parse(extRaw) as unknown;
        if (Array.isArray(parsed)) {
          const items: JargonListItem[] = [];
          const seen = new Set<string>();
          for (const entry of parsed) {
            if (typeof entry !== 'string' || !entry) continue;
            if ((OFFICIAL_IDS as string[]).includes(entry)) {
              const id = entry as OfficialJargonId;
              const key = `preset:${id}`;
              if (!seen.has(key)) {
                seen.add(key);
                items.push({ key, kind: 'preset', id });
              }
            } else {
              const key = `custom:${entry}`;
              if (!seen.has(key)) {
                seen.add(key);
                items.push({
                  key,
                  kind: 'custom',
                  tin: entry,
                  name: customTinNames[entry],
                });
              }
            }
          }
          return items;
        }
      } catch {
        // Fallback to activeJargonPresets + activeJargonCustomTins
      }
    }

    const items: JargonListItem[] = [];
    for (const id of store.activeJargonPresets) {
      items.push({ key: `preset:${id}`, kind: 'preset', id });
    }
    for (const tin of store.activeJargonCustomTins) {
      items.push({
        key: `custom:${tin}`,
        kind: 'custom',
        tin,
        name: customTinNames[tin],
      });
    }
    return items;
  });

  $effect(() => {
    if (!open) return;
    const missingIds = userPermissionEntries
      .map((u) => u.userId)
      .filter((uid) => !(uid in store.userProfiles) && !(uid in resolvedUsers));
    if (missingIds.length === 0) return;

    void api
      .resolveUsers(missingIds)
      .then((profiles) => {
        if (profiles.length === 0) return;
        const next = { ...resolvedUsers };
        for (const p of profiles) {
          next[p.user_id.toLowerCase()] = p;
        }
        resolvedUsers = next;
      })
      .catch(() => {
        // Non-fatal if user profile resolution fails
      });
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

  async function handleSelectDefaultRole(preset: RoomRolePreset): Promise<void> {
    roleMenuOpen = false;
    busy = true;
    errorMessage = null;
    try {
      const { rAuth, postmask } = rolePresetValues(preset);
      const nextRUsers = { ...rAuthMap.users };
      const nextPUsers = { ...postmaskMap.users };
      // Ensure at least one room owner exists
      const anyOwner = Object.values(nextRUsers).some((v) => (v & PERM_OWNERSHIP) !== 0);
      if (!anyOwner && store.currentUserId) {
        nextRUsers[store.currentUserId.toLowerCase()] = PERM_ALL;
        nextPUsers[store.currentUserId.toLowerCase()] = rolePresetValues('gm').postmask;
      }
      await store.updateRoomAuth({
        rAuth: { default: rAuth, users: nextRUsers },
        postmask: { default: postmask, users: nextPUsers },
      });
    } catch (err) {
      errorMessage = err instanceof Error ? err.message : 'デフォルト権限の更新に失敗しました';
    } finally {
      busy = false;
    }
  }

  async function handleSetUserRole(userId: string, preset: RoomRolePreset): Promise<void> {
    roleMenuOpen = false;
    const target = userPermissionEntries.find((u) => u.userId === userId);
    if (target?.isOwner && preset !== 'gm' && ownerCount <= 1) {
      errorMessage = '部屋のオーナー権限（GM）を0人にすることはできません';
      return;
    }

    busy = true;
    errorMessage = null;
    try {
      await store.setUserRole(userId, preset);
    } catch (err) {
      errorMessage = err instanceof Error ? err.message : 'ユーザ権限の更新に失敗しました';
    } finally {
      busy = false;
    }
  }

  async function handleSelectRole(preset: RoomRolePreset): Promise<void> {
    if (!activeRoleTarget) return;
    if (activeRoleTarget === DEFAULT_ROLE_TARGET) {
      await handleSelectDefaultRole(preset);
    } else {
      await handleSetUserRole(activeRoleTarget, preset);
    }
  }

  const activeRolePreset = $derived.by<RoomRolePreset | 'custom' | null>(() => {
    if (!activeRoleTarget) return null;
    if (activeRoleTarget === DEFAULT_ROLE_TARGET) return defaultRolePreset;
    return userPermissionEntries.find((u) => u.userId === activeRoleTarget)?.preset ?? null;
  });

  async function handleRemoveUser(userId: string): Promise<void> {
    const target = userPermissionEntries.find((u) => u.userId === userId);
    if (target?.isOwner && ownerCount <= 1) {
      errorMessage = '最後のオーナーを権限一覧から削除することはできません';
      return;
    }

    busy = true;
    errorMessage = null;
    try {
      const nextRUsers = { ...rAuthMap.users };
      const nextPUsers = { ...postmaskMap.users };
      delete nextRUsers[userId];
      delete nextPUsers[userId];
      await store.updateRoomAuth({
        rAuth: { default: rAuthMap.default, users: nextRUsers },
        postmask: { default: postmaskMap.default, users: nextPUsers },
      });
    } catch (err) {
      errorMessage = err instanceof Error ? err.message : 'ユーザの削除に失敗しました';
    } finally {
      busy = false;
    }
  }

  function openAddUserDialog(): void {
    lookupUsername = '';
    lookupResult = null;
    lookupError = null;
    addUserDialogOpen = true;
  }

  async function runUserLookup(rawName: string): Promise<void> {
    const clean = rawName.trim().replace(/^@+/, '').toLowerCase();
    if (!clean) {
      lookupResult = null;
      lookupError = null;
      return;
    }
    lookupLoading = true;
    lookupError = null;
    try {
      const profile = await api.lookupUser(clean);
      lookupResult = profile;
      resolvedUsers = {
        ...resolvedUsers,
        [profile.user_id.toLowerCase()]: profile,
      };
    } catch (err) {
      lookupResult = null;
      if (err instanceof AlhalteApiError && err.status === 404) {
        lookupError = '該当するユーザが見つかりません';
      } else if (err instanceof AlhalteApiError && err.status === 400) {
        lookupError = 'ユーザ名は小文字英数字と _（3〜32文字）で入力してください';
      } else {
        lookupError = err instanceof Error ? err.message : 'ユーザ検索に失敗しました';
      }
    } finally {
      lookupLoading = false;
    }
  }

  function handleLookupInput(): void {
    lookupResult = null;
    lookupError = null;
    if (lookupDebounceTimer) clearTimeout(lookupDebounceTimer);
    const clean = lookupUsername.trim().replace(/^@+/, '').toLowerCase();
    if (/^[a-z0-9_]{3,32}$/.test(clean)) {
      lookupDebounceTimer = setTimeout(() => {
        void runUserLookup(clean);
      }, 250);
    }
  }

  async function confirmAddUser(): Promise<void> {
    if (!lookupResult) return;
    busy = true;
    errorMessage = null;
    try {
      await store.setUserRole(lookupResult.user_id, 'pl');
      addUserDialogOpen = false;
    } catch (err) {
      lookupError = err instanceof Error ? err.message : 'ユーザの追加に失敗しました';
    } finally {
      busy = false;
    }
  }

  async function persistJargonItems(nextItems: JargonListItem[]): Promise<void> {
    busy = true;
    errorMessage = null;
    try {
      const presets: OfficialJargonId[] = [];
      const customTins: string[] = [];
      const extensions: string[] = [];
      for (const item of nextItems) {
        if (item.kind === 'preset') {
          presets.push(item.id);
          extensions.push(item.id);
        } else {
          customTins.push(item.tin);
          extensions.push(item.tin);
        }
      }
      await store.setRoomJargon(presets, customTins);
      if (lobbyRoomDataAddr) {
        await store.mutateState(lobbyRoomDataAddr, {
          extensions: JSON.stringify(extensions),
        });
      }
    } catch (err) {
      errorMessage = err instanceof Error ? err.message : 'Jargon 設定の保存に失敗しました';
    } finally {
      busy = false;
    }
  }

  async function handleAddOfficialJargon(id: OfficialJargonId): Promise<void> {
    officialJargonMenuOpen = false;
    if (jargonItems.some((item) => item.kind === 'preset' && item.id === id)) {
      return;
    }
    await persistJargonItems([
      ...jargonItems,
      { key: `preset:${id}`, kind: 'preset', id },
    ]);
  }

  async function handleDeleteJargon(index: number): Promise<void> {
    const copy = [...jargonItems];
    copy.splice(index, 1);
    await persistJargonItems(copy);
  }

  async function handleDropJargon(targetIndex: number): Promise<void> {
    if (!draggingJargonKey) return;
    const fromIndex = jargonItems.findIndex((i) => i.key === draggingJargonKey);
    draggingJargonKey = null;
    if (fromIndex === -1 || fromIndex === targetIndex) return;
    const copy = [...jargonItems];
    const [moved] = copy.splice(fromIndex, 1);
    copy.splice(targetIndex, 0, moved);
    await persistJargonItems(copy);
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
      if (!jargonItems.some((item) => item.kind === 'custom' && item.tin === res.tin_id)) {
        await persistJargonItems([
          ...jargonItems,
          { key: `custom:${res.tin_id}`, kind: 'custom', tin: res.tin_id, name: file.name },
        ]);
      }
    } catch (err) {
      errorMessage = err instanceof Error ? err.message : 'Luau スクリプトのアップロードに失敗しました';
    } finally {
      input.value = '';
      busy = false;
    }
  }

  function closeModal(): void {
    open = false;
    onClose?.();
  }
</script>

<Dialog
  bind:open
  headline="部屋設定"
  divider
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
                onclick={(e) =>
                  openRoleMenu(DEFAULT_ROLE_TARGET, e.currentTarget as HTMLElement)}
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
                  onclick={(e) =>
                    openRoleMenu(entry.userId, e.currentTarget as HTMLElement)}
                >
                  {ROLE_LABELS[entry.preset]}
                  {#snippet end()}<Icon>arrow_drop_down</Icon>{/snippet}
                </Button>
                <IconButton
                  type="button"
                  variant="text"
                  aria-label="ユーザ権限を削除"
                  disabled={busy || (entry.isOwner && ownerCount <= 1)}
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
          {@const presetInfo = OFFICIAL_JARGON_PRESETS[id]}
          {@const meta = jargonMetas[`preset:${id}`]}
          {@const alreadyAdded = jargonItems.some((item) => item.kind === 'preset' && item.id === id)}
          <MenuItem
            disabled={alreadyAdded}
            onclick={() => handleAddOfficialJargon(id)}
          >
            {#snippet start()}
              {#if meta?.iconUrl}
                <img class="jargon-menu-icon" src={meta.iconUrl} alt="" />
              {:else}
                <Icon>extension</Icon>
              {/if}
            {/snippet}
            {meta?.label ?? presetInfo.label}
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
                void handleDropJargon(idx);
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
                {meta?.label ?? OFFICIAL_JARGON_PRESETS[item.id].label}
              {:else}
                {meta?.label ?? item.name ?? meta?.name ?? `カスタム Jargon (${item.tin.slice(0, 10)}...)`}
              {/if}
              {#snippet supportingText()}
                {#if item.kind === 'preset'}
                  {meta?.description ?? OFFICIAL_JARGON_PRESETS[item.id].description}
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
    <Button type="button" variant="filled" onclick={closeModal}>閉じる</Button>
  {/snippet}

  <!-- Shared role selector menu inside Dialog so showModal() does not mark it inert -->
  <AdaptiveMenu
    bind:open={roleMenuOpen}
    anchor={roleMenuAnchor}
    portrait={false}
    placement="bottom-end"
  >
    {#if activeRoleTarget}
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
<Dialog bind:open={addUserDialogOpen} headline="ユーザの追加">
  <div class="add-user-body">
    <form
      onsubmit={(e) => {
        e.preventDefault();
        void runUserLookup(lookupUsername);
      }}
    >
      <TextField
        label="ユーザ名"
        prefixText="@"
        variant="outlined"
        bind:value={lookupUsername}
        oninput={handleLookupInput}
        placeholder="username"
      >
        {#snippet end()}
          <IconButton
            type="submit"
            variant="text"
            aria-label="ユーザを検索"
            disabled={lookupLoading || !lookupUsername.trim()}
          >
            <Icon>search</Icon>
          </IconButton>
        {/snippet}
      </TextField>
    </form>

    {#if lookupLoading}
      <LinearProgress indeterminate />
    {:else if lookupResult}
      <div class="matched-user-card">
        {#if lookupResult.icon}
          <img
            class="user-avatar-img"
            src={api.downloadUrl(lookupResult.icon)}
            alt={lookupResult.dispname}
          />
        {:else}
          <div class="user-avatar-fallback">
            {(lookupResult.dispname || lookupResult.username).slice(0, 1).toUpperCase()}
          </div>
        {/if}
        <div class="matched-user-meta">
          <span class="matched-dispname">{lookupResult.dispname}</span>
          <span class="matched-handle">@{lookupResult.username}</span>
        </div>
      </div>
    {:else if lookupError}
      <p class="lookup-error">{lookupError}</p>
    {/if}
  </div>

  {#snippet actions()}
    <Button
      type="button"
      variant="outlined"
      onclick={() => (addUserDialogOpen = false)}
    >
      キャンセル
    </Button>
    <Button
      type="button"
      variant="filled"
      disabled={busy || !lookupResult}
      onclick={confirmAddUser}
    >
      確定
    </Button>
  {/snippet}
</Dialog>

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

  :global(.m3e-segmented-list) {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  :global(.m3e-segmented-list > li > .np-item) {
    background: var(--np-color-surface-container-low);
    border-radius: var(--np-shape-corner-extra-small, 4px);
    overflow: hidden;
  }

  :global(.m3e-segmented-list > li:first-child > .np-item) {
    border-top-left-radius: var(--np-shape-corner-large, 16px);
    border-top-right-radius: var(--np-shape-corner-large, 16px);
  }

  :global(.m3e-segmented-list > li:last-child > .np-item) {
    border-bottom-left-radius: var(--np-shape-corner-large, 16px);
    border-bottom-right-radius: var(--np-shape-corner-large, 16px);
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

  .hidden-file-input {
    display: none;
  }

  .error-banner {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    padding: 0.75rem 1rem;
    border-radius: var(--np-shape-corner-medium);
    background: var(--np-color-error-container);
    color: var(--np-color-on-error-container);
    font-size: 0.875rem;
  }

  .add-user-body {
    display: flex;
    flex-direction: column;
    gap: 1rem;
    padding-top: 0.5rem;
  }

  .matched-user-card {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    padding: 0.75rem;
    border-radius: var(--np-shape-corner-medium);
    background: var(--np-color-surface-container);
  }

  .matched-user-meta {
    display: flex;
    flex-direction: column;
  }

  .matched-dispname {
    font-weight: 600;
    color: var(--np-color-on-surface);
  }

  .matched-handle {
    font-size: 0.8125rem;
    color: var(--np-color-on-surface-variant);
  }

  .lookup-error {
    margin: 0;
    font-size: 0.875rem;
    color: var(--np-color-error);
  }
</style>
