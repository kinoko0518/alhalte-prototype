<script lang="ts">
  import { onMount } from "svelte";
  import {
    Button,
    Card,
    Dialog,
    Divider,
    ExtendedFab,
    IconButton,
    LinearProgress,
    MenuItem,
    Snackbar,
    TextField,
  } from "noph-ui";
  import { Icon } from "noph-ui/icons";
  import logoBlack from "../../../assets/logo-black.png";
  import logoWhite from "../../../assets/logo-white.png";
  import { AlhalteApi, AlhalteApiError } from "../../lib/api";
  import { buildDefaultRoomZip } from "../../lib/orfevre";
  import {
    BINDING_LOBBY_LOG_PREFIX,
    BINDING_LOBBY_ROOMDATA,
    BINDING_SCENE_LOG_PREFIX,
    BINDING_SCENE_TABLETOP,
    PERM_ALL,
    PERM_READ,
    PERM_READ_WRITE,
    POSTMASK_PASSTHROUGH,
    ROOT_MANIFEST_ID,
    formatAddress64,
    parseManifestRecord,
    serializeManifest,
  } from "../../lib/roomStore.svelte";
  import type {
    RequirementResponse,
    RoomSummary,
    SessionInfo,
  } from "../../lib/types";
  import { usePortrait } from "../../utils/viewport.svelte";
  import AdaptiveMenu from "../ui/AdaptiveMenu.svelte";
  import AccountSettingsDialog from "./AccountSettingsDialog.svelte";
  import AuthScreen from "./AuthScreen.svelte";
  import HomeZipImportDialog from "./HomeZipImportDialog.svelte";

  interface Props {
    api?: AlhalteApi;
    onNavigateRoom?: (roomId: string) => void;
  }

  let { api = new AlhalteApi(), onNavigateRoom }: Props = $props();

  const portrait = usePortrait();

  let initializing = $state(true);
  let busy = $state(false);
  let currentUser = $state<SessionInfo | null>(null);
  let allowRegister = $state(true);
  let requirement = $state<RequirementResponse | null>(null);

  // Logged-in room management fields
  let ownedRooms = $state<RoomSummary[]>([]);
  let roomsLoading = $state(false);
  let roomError = $state<string | null>(null);

  // Topbar account menu & settings dialog state
  let accountAnchorEl = $state<HTMLElement | undefined>(undefined);
  let accountMenuOpen = $state(false);
  let wasAccountMenuOpenOnDown = false;
  let accountSettingsOpen = $state(false);

  // Create room dialog state
  let createDialogOpen = $state(false);
  let newRoomName = $state("");
  let createError = $state<string | null>(null);
  let importZipInput = $state<HTMLInputElement | undefined>(undefined);
  let zipImportDialog = $state<
    ReturnType<typeof HomeZipImportDialog> | undefined
  >(undefined);

  // Safe room deletion dialog state
  let deleteDialogOpen = $state(false);
  let deleteTargetRoom = $state<RoomSummary | null>(null);
  let deleteConfirmInput = $state("");
  let deletingRoom = $state(false);
  let deleteError = $state<string | null>(null);

  // Toast snackbar state
  let toastOpen = $state(false);
  let toastMessage = $state("");

  const deleteRoomLabel = $derived(
    deleteTargetRoom
      ? deleteTargetRoom.room_meta.trim() || deleteTargetRoom.room_id
      : "",
  );

  const expectedDeleteConfirm = $derived(
    currentUser && deleteTargetRoom
      ? `${currentUser.username}/${deleteRoomLabel}`
      : "",
  );

  function showToast(message: string): void {
    toastMessage = message;
    toastOpen = true;
  }

  function roomDisplayName(room: RoomSummary): string {
    return room.room_meta.trim() || "名称未設定の部屋";
  }

  function extractRoomId(raw: string): string {
    const trimmed = raw.trim();
    if (!trimmed) return "";
    const match = /\/banquette\/([A-Za-z0-9_-]{9})/.exec(trimmed);
    if (match) return match[1];
    return trimmed;
  }

  function navigateToRoom(roomId: string): void {
    const cleanId = extractRoomId(roomId);
    if (!cleanId) return;
    if (onNavigateRoom) {
      onNavigateRoom(cleanId);
    } else if (typeof window !== "undefined") {
      window.location.assign(`/banquette/${encodeURIComponent(cleanId)}`);
    }
  }

  async function refreshOwnedRooms(): Promise<void> {
    roomsLoading = true;
    roomError = null;
    try {
      ownedRooms = await api.listRooms();
    } catch (err) {
      roomError =
        err instanceof Error ? err.message : "部屋一覧の取得に失敗しました";
    } finally {
      roomsLoading = false;
    }
  }

  async function loadInitialSession(): Promise<void> {
    initializing = true;
    try {
      const [curResult, reqResult] = await Promise.allSettled([
        api.current(),
        api.getRequirement(),
      ]);

      if (reqResult.status === "fulfilled") {
        requirement = reqResult.value;
        allowRegister = true;
      } else {
        const reason = reqResult.reason;
        if (reason instanceof AlhalteApiError && reason.status === 403) {
          allowRegister = false;
        }
      }

      if (curResult.status === "fulfilled") {
        currentUser = curResult.value;
        await refreshOwnedRooms();
      } else {
        currentUser = null;
      }
    } finally {
      initializing = false;
    }
  }

  onMount(() => {
    void loadInitialSession();
  });

  async function handleAuthenticated(session: SessionInfo): Promise<void> {
    currentUser = session;
    await refreshOwnedRooms();
  }

  function handleAccountPointerDown(): void {
    wasAccountMenuOpenOnDown = accountMenuOpen;
  }

  function toggleAccountMenu(): void {
    if (wasAccountMenuOpenOnDown) {
      wasAccountMenuOpenOnDown = false;
      accountMenuOpen = false;
      return;
    }
    wasAccountMenuOpenOnDown = false;
    accountMenuOpen = true;
  }

  async function handleLogout(): Promise<void> {
    accountMenuOpen = false;
    busy = true;
    roomError = null;
    try {
      await api.logout();
      currentUser = null;
      ownedRooms = [];
    } catch (err) {
      roomError =
        err instanceof Error ? err.message : "ログアウトに失敗しました";
    } finally {
      busy = false;
    }
  }

  async function initializeLobbyManifestIfNeeded(
    roomId: string,
    title: string,
    ownerId: string,
  ): Promise<void> {
    const records = await api.listManifests(roomId);
    const rootRecord = records.find(
      (r) => r.manifest_id.toLowerCase().padStart(8, "0") === ROOT_MANIFEST_ID,
    );
    if (!rootRecord) return;

    const parsed = parseManifestRecord(rootRecord);
    const hasLobbyRoomData = parsed.states.some(
      (s) => s.binding === BINDING_LOBBY_ROOMDATA,
    );
    const hasTabletop = parsed.states.some(
      (s) => s.binding === BINDING_SCENE_TABLETOP,
    );
    const hasMainLog = parsed.channels.some((c) =>
      c.binding.startsWith(BINDING_SCENE_LOG_PREFIX),
    );
    const hasLobbyLogs = parsed.channels.some((c) =>
      c.binding.startsWith(BINDING_LOBBY_LOG_PREFIX),
    );

    const uid = ownerId.toLowerCase();
    let roomDataPtr =
      parsed.states.find((s) => s.binding === BINDING_LOBBY_ROOMDATA)?.ptr ?? 0;
    let tabletopPtr =
      parsed.states.find((s) => s.binding === BINDING_SCENE_TABLETOP)?.ptr ?? 0;

    if (!hasLobbyRoomData || !hasTabletop || !hasMainLog || !hasLobbyLogs) {
      const nextStates = parsed.states.map((s) => ({
        binding: s.binding,
        ptr: s.ptr,
        auth: s.auth,
      }));
      const nextChannels = parsed.channels.map((c) => ({
        binding: c.binding,
        ptr: c.ptr,
        auth: c.auth,
      }));
      let nextStatePtr =
        nextStates.reduce((max, s) => Math.max(max, s.ptr), 0) + 1;
      let nextChanPtr =
        nextChannels.reduce((max, c) => Math.max(max, c.ptr), 0) + 1;

      if (!hasLobbyRoomData) {
        roomDataPtr = nextStatePtr++;
        nextStates.push({
          binding: BINDING_LOBBY_ROOMDATA,
          ptr: roomDataPtr,
          auth: { default: PERM_READ, users: uid ? { [uid]: PERM_ALL } : {} },
        });
      }
      if (!hasTabletop) {
        tabletopPtr = nextStatePtr++;
        nextStates.push({
          binding: BINDING_SCENE_TABLETOP,
          ptr: tabletopPtr,
          auth: {
            default: PERM_READ_WRITE,
            users: uid ? { [uid]: PERM_ALL } : {},
          },
        });
      }
      if (!hasMainLog) {
        nextChannels.push({
          binding: `${BINDING_SCENE_LOG_PREFIX}シーン`,
          ptr: nextChanPtr++,
          auth: {
            default: PERM_READ_WRITE,
            users: uid ? { [uid]: PERM_ALL } : {},
          },
        });
      }
      if (!hasLobbyLogs) {
        nextChannels.push(
          {
            binding: `${BINDING_LOBBY_LOG_PREFIX}雑談`,
            ptr: nextChanPtr++,
            auth: {
              default: PERM_READ_WRITE,
              users: uid ? { [uid]: PERM_ALL } : {},
            },
          },
          {
            binding: `${BINDING_LOBBY_LOG_PREFIX}情報`,
            ptr: nextChanPtr++,
            auth: {
              default: PERM_READ_WRITE,
              users: uid ? { [uid]: PERM_ALL } : {},
            },
          },
        );
      }

      const body = serializeManifest({
        roomAuth: parsed.roomAuth ?? {
          default: PERM_READ_WRITE,
          users: uid ? { [uid]: PERM_ALL } : {},
        },
        postmask: parsed.postmask ?? {
          default: POSTMASK_PASSTHROUGH,
          users: uid ? { [uid]: 0b11111111 } : {},
        },
        states: nextStates,
        channels: nextChannels,
      });
      await api.setManifest(roomId, ROOT_MANIFEST_ID, body);
    }

    if (roomDataPtr > 0) {
      await api.mutateState(
        roomId,
        formatAddress64(ROOT_MANIFEST_ID, roomDataPtr),
        {
          name: title,
          "jargon.presets": JSON.stringify(["coc6", "cccl", "aozora"]),
          "jargon.custom_tins": JSON.stringify([]),
        },
      );
    }
    if (tabletopPtr > 0) {
      await api.mutateState(
        roomId,
        formatAddress64(ROOT_MANIFEST_ID, tabletopPtr),
        {},
      );
    }
  }

  function openCreateDialog(): void {
    newRoomName = "";
    createError = null;
    createDialogOpen = true;
  }

  async function handleCreateRoom(event?: SubmitEvent): Promise<void> {
    event?.preventDefault();
    if (!currentUser || busy) return;
    busy = true;
    createError = null;
    const title = newRoomName.trim() || "新しい部屋";
    try {
      let roomId: string;
      try {
        const zipBytes = await buildDefaultRoomZip(currentUser.user_id, title);
        const res = await api.importRoom(zipBytes, title);
        roomId = res.room_id;
      } catch (wasmOrImportErr) {
        if (wasmOrImportErr instanceof AlhalteApiError) {
          throw wasmOrImportErr;
        }
        const res = await api.newRoom(title);
        roomId = res.room_id;
        try {
          await initializeLobbyManifestIfNeeded(
            roomId,
            title,
            currentUser.user_id,
          );
        } catch {
          // Non-fatal in minimal mock
        }
      }
      createDialogOpen = false;
      navigateToRoom(roomId);
    } catch (err) {
      if (err instanceof AlhalteApiError && err.status === 403) {
        createError = "部屋の作成が許可されていません";
      } else {
        createError =
          err instanceof Error ? err.message : "部屋の作成に失敗しました";
      }
    } finally {
      busy = false;
    }
  }

  async function handleZipFileSelected(event: Event): Promise<void> {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = "";
    if (!file || !currentUser) return;
    createDialogOpen = false;
    roomError = null;
    await zipImportDialog?.startFromFile(file);
  }

  function openDeleteDialog(room: RoomSummary): void {
    deleteTargetRoom = room;
    deleteConfirmInput = "";
    deleteError = null;
    deleteDialogOpen = true;
  }

  async function handleConfirmDelete(): Promise<void> {
    if (
      !deleteTargetRoom ||
      deletingRoom ||
      !expectedDeleteConfirm ||
      deleteConfirmInput !== expectedDeleteConfirm
    ) {
      return;
    }
    const target = deleteTargetRoom;
    const label = deleteRoomLabel;
    deletingRoom = true;
    deleteError = null;
    try {
      await api.deleteRoom(target.room_id);
      ownedRooms = ownedRooms.filter((r) => r.room_id !== target.room_id);
      deleteDialogOpen = false;
      deleteTargetRoom = null;
      deleteConfirmInput = "";
      showToast(`「${label}」を削除しました`);
    } catch (err) {
      if (err instanceof AlhalteApiError) {
        deleteError = err.body || err.message;
      } else {
        deleteError =
          err instanceof Error ? err.message : "部屋の削除に失敗しました";
      }
    } finally {
      deletingRoom = false;
    }
  }
</script>

{#snippet fabAddIcon()}
  <Icon>add</Icon>
{/snippet}

{#if initializing || !currentUser}
  <AuthScreen
    {api}
    {initializing}
    {allowRegister}
    {requirement}
    onAuthenticated={handleAuthenticated}
  />
{:else}
  <div class="home-container" data-testid="home-screen">
    <header class="home-topbar">
      <IconButton
        bind:element={accountAnchorEl}
        type="button"
        variant="text"
        aria-label="アカウントメニュー"
        onpointerdown={handleAccountPointerDown}
        onclick={toggleAccountMenu}
      >
        {#if currentUser.icon}
          <img
            class="topbar-avatar-img"
            src={api.downloadUrl(currentUser.icon)}
            alt={currentUser.dispname}
          />
        {:else}
          <span class="topbar-avatar-fallback" aria-hidden="true">
            {(currentUser.dispname || currentUser.username)
              .slice(0, 1)
              .toUpperCase()}
          </span>
        {/if}
      </IconButton>
    </header>

    <div class="home-content-wrapper">
      <!-- Expressive Hero Banner -->
      <section class="hero-banner" data-testid="home-hero-banner">
        <div class="hero-brand">
          <img class="hero-logo logo-light" src={logoBlack} alt="Alhalte" />
          <img class="hero-logo logo-dark" src={logoWhite} alt="Alhalte" />
          <div class="hero-underline" aria-hidden="true"></div>
        </div>
      </section>

      <div class="section-header-row">
        <h2 class="section-heading">所有している部屋</h2>
      </div>

      {#if roomError}
        <div class="error-banner" role="alert">
          <Icon>error</Icon>
          <span>{roomError}</span>
        </div>
      {/if}

      <main class="rooms-grid" data-testid="owned-rooms-list">
        {#if roomsLoading}
          <div class="rooms-loading-bar">
            <LinearProgress indeterminate />
          </div>
        {:else if ownedRooms.length === 0}
          <div class="no-rooms-card" data-testid="no-rooms-message">
            <div class="empty-icon-circle">
              <Icon>meeting_room</Icon>
            </div>
            <p class="empty-title">まだ作成した部屋がありません</p>
          </div>
        {:else}
          {#each ownedRooms as room (room.room_id)}
            <div
              class="room-card-wrapper"
              data-testid="room-card-{room.room_id}"
              role="button"
              tabindex="0"
              onclick={() => navigateToRoom(room.room_id)}
              onkeydown={(e) => {
                if (e.key === "Enter" || e.key === " ") {
                  e.preventDefault();
                  navigateToRoom(room.room_id);
                }
              }}
            >
              <Card variant="elevated">
                <div class="room-card-body">
                  <div class="room-card-top">
                    <div class="room-avatar" aria-hidden="true">
                      <Icon>fort</Icon>
                    </div>
                    <div class="room-title-group">
                      <h3 class="room-card-name">{roomDisplayName(room)}</h3>
                      <div class="room-meta-chips">
                        <span class="room-id-chip">
                          ID: {room.room_id}
                        </span>
                        <span class="room-owner-chip">
                          @{currentUser.username}
                        </span>
                      </div>
                    </div>
                    <IconButton
                      type="button"
                      variant="text"
                      size="xs"
                      aria-label="部屋を削除"
                      onclick={(e) => {
                        e.stopPropagation();
                        openDeleteDialog(room);
                      }}
                    >
                      <Icon>delete</Icon>
                    </IconButton>
                  </div>

                  <div class="room-card-actions">
                    <Button
                      type="button"
                      variant="filled"
                      size="s"
                      onclick={(e) => {
                        e.stopPropagation();
                        navigateToRoom(room.room_id);
                      }}
                    >
                      入室する
                    </Button>
                  </div>
                </div>
              </Card>
            </div>
          {/each}
        {/if}
      </main>
    </div>

    <div class="fab-container">
      <ExtendedFab
        variant="primary"
        size="s"
        icon={fabAddIcon}
        label="部屋の新規作成"
        onclick={openCreateDialog}
        data-testid="create-room-button"
      />
    </div>

    <!-- Account Menu -->
    <AdaptiveMenu
      bind:open={accountMenuOpen}
      anchor={accountAnchorEl}
      portrait={portrait.current}
      headline="アカウント"
      placement="bottom-end"
      options={{ offset: 6, estimatedWidth: 220, estimatedHeight: 200 }}
    >
      <div class="account-menu-header">
        <span class="account-menu-dispname">{currentUser.dispname}</span>
        <span class="account-menu-username">@{currentUser.username}</span>
      </div>
      <Divider />
      <MenuItem
        onclick={() => {
          accountMenuOpen = false;
          accountSettingsOpen = true;
        }}
      >
        {#snippet start()}
          <Icon>manage_accounts</Icon>
        {/snippet}
        アカウント設定
      </MenuItem>
      <MenuItem onclick={handleLogout}>
        {#snippet start()}
          <Icon>logout</Icon>
        {/snippet}
        ログアウト
      </MenuItem>
    </AdaptiveMenu>

    <!-- Account Settings Dialog -->
    <AccountSettingsDialog
      bind:open={accountSettingsOpen}
      {api}
      user={currentUser}
      onUpdated={(updated) => {
        currentUser = updated;
        showToast("アカウント設定を保存しました");
      }}
    />

    <!-- Create Room Dialog -->
    <Dialog bind:open={createDialogOpen} headline="部屋の作成">
      <form class="dialog-form" onsubmit={handleCreateRoom}>
        <TextField
          variant="outlined"
          label="部屋名"
          placeholder="新しい部屋"
          bind:value={newRoomName}
          disabled={busy}
          class="dialog-text-field"
        />

        <Divider />

        <div class="zip-import-row">
          <span class="zip-import-label">
            バックアップやテンプレート ZIP から作成・移管
          </span>
          <input
            bind:this={importZipInput}
            type="file"
            accept=".zip,application/zip"
            class="hidden-file-input"
            onchange={handleZipFileSelected}
          />
          <Button
            type="button"
            variant="tonal"
            disabled={busy}
            onclick={() => importZipInput?.click()}
          >
            {#snippet start()}<Icon>folder_zip</Icon>{/snippet}
            部屋 ZIP から作成・移管
          </Button>
        </div>

        {#if createError}
          <div class="error-banner" role="alert">
            <Icon>error</Icon>
            <span>{createError}</span>
          </div>
        {/if}
      </form>
      {#snippet actions()}
        <Button
          type="button"
          variant="outlined"
          disabled={busy}
          onclick={() => {
            createDialogOpen = false;
          }}
        >
          キャンセル
        </Button>
        <Button
          type="button"
          variant="filled"
          disabled={busy}
          onclick={() => void handleCreateRoom()}
        >
          作成して入室
        </Button>
      {/snippet}
    </Dialog>

    <!-- Safe Room Deletion Dialog -->
    <Dialog
      bind:open={deleteDialogOpen}
      headline="部屋を削除"
      onclose={() => {
        if (!deletingRoom) {
          deleteTargetRoom = null;
          deleteConfirmInput = "";
          deleteError = null;
        }
      }}
    >
      <div class="dialog-form">
        <div class="error-banner" role="alert">
          <Icon>warning</Icon>
          <span> この操作は取り消せません！ </span>
        </div>

        <p class="delete-confirm-prompt">
          削除を確定するには、以下を手動で入力してください：
          <code class="delete-confirm-target">{expectedDeleteConfirm}</code>
        </p>

        <TextField
          variant="outlined"
          label="確認入力 (username/部屋名)"
          placeholder={expectedDeleteConfirm}
          bind:value={deleteConfirmInput}
          disabled={deletingRoom}
          autocomplete="off"
          class="dialog-text-field"
        />

        {#if deleteError}
          <div class="error-banner" role="alert">
            <Icon>error</Icon>
            <span>{deleteError}</span>
          </div>
        {/if}
      </div>
      {#snippet actions()}
        <Button
          type="button"
          variant="outlined"
          disabled={deletingRoom}
          onclick={() => {
            deleteDialogOpen = false;
          }}
        >
          キャンセル
        </Button>
        <Button
          type="button"
          variant="filled"
          class="destructive-confirm-btn"
          disabled={deletingRoom ||
            !expectedDeleteConfirm ||
            deleteConfirmInput !== expectedDeleteConfirm}
          onclick={() => void handleConfirmDelete()}
        >
          削除する
        </Button>
      {/snippet}
    </Dialog>

    <!-- ZIP Import & Account Remapping Dialog -->
    <HomeZipImportDialog
      bind:this={zipImportDialog}
      {api}
      {currentUser}
      bind:busy
      onImported={navigateToRoom}
      onError={(msg) => {
        roomError = msg;
      }}
    />

    <Snackbar bind:open={toastOpen} label={toastMessage} timeout={3000} />
  </div>
{/if}

<style>
  /* Shared light/dark logo toggle */
  .logo-dark {
    display: none;
  }

  @media (prefers-color-scheme: dark) {
    :global(:root:not([data-theme="light"])) .logo-light {
      display: none;
    }
    :global(:root:not([data-theme="light"])) .logo-dark {
      display: block;
    }
  }

  :global(:root[data-theme="dark"]) .logo-light {
    display: none;
  }
  :global(:root[data-theme="dark"]) .logo-dark {
    display: block;
  }
  :global(:root[data-theme="light"]) .logo-light {
    display: block;
  }
  :global(:root[data-theme="light"]) .logo-dark {
    display: none;
  }

  /* Logged-in M3 Expressive Home screen */
  .home-container {
    position: relative;
    min-height: 100dvh;
    display: flex;
    flex-direction: column;
    box-sizing: border-box;
    background-color: var(--np-color-background);
    color: var(--np-color-on-background);
    overflow-y: auto;
  }

  .home-topbar {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    padding: 12px 20px 0;
  }

  .topbar-avatar-img,
  .topbar-avatar-fallback {
    width: 32px;
    height: 32px;
    border-radius: var(--np-shape-corner-full);
    object-fit: cover;
    display: flex;
    align-items: center;
    justify-content: center;
    background: var(--np-color-primary-container);
    color: var(--np-color-on-primary-container);
    font-size: 0.9rem;
    font-weight: 700;
  }

  .account-menu-header {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 10px 16px;
  }

  .account-menu-dispname {
    font-size: 0.95rem;
    font-weight: 700;
    color: var(--np-color-on-surface);
  }

  .account-menu-username {
    font-size: 0.8rem;
    color: var(--np-color-on-surface-variant);
  }

  .home-content-wrapper {
    width: 100%;
    max-width: 1120px;
    margin: 0 auto;
    padding: 8px 24px 112px;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: 24px;
  }

  .hero-banner {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: center;
    gap: 20px;
    padding: 16px 8px 8px;
  }

  .hero-brand {
    display: flex;
    flex-direction: column;
    gap: 10px;
    width: fit-content;
    max-width: 100%;
  }

  .hero-logo {
    max-width: 100%;
    max-height: 144px;
    width: auto;
    object-fit: contain;
  }

  .hero-underline {
    height: 7pt;
    border-radius: var(--np-shape-corner-full);
    background: linear-gradient(
      90deg,
      var(--np-color-primary) 0%,
      var(--np-color-secondary) 55%,
      var(--np-color-tertiary) 100%
    );
  }

  .section-header-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 12px;
  }

  .section-heading {
    margin: 0;
    font-size: 1.3rem;
    font-weight: 700;
    color: var(--np-color-on-surface);
  }

  .rooms-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(300px, 1fr));
    gap: 16px;
  }

  .rooms-loading-bar {
    grid-column: 1 / -1;
  }

  .no-rooms-card {
    grid-column: 1 / -1;
    padding: 48px 24px;
    border-radius: var(--np-shape-corner-extra-large);
    background: var(--np-color-surface-container-low);
    border: 1px dashed var(--np-color-outline-variant);
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: 10px;
    color: var(--np-color-on-surface-variant);
  }

  .empty-icon-circle {
    width: 56px;
    height: 56px;
    border-radius: var(--np-shape-corner-full);
    background: var(--np-color-secondary-container);
    color: var(--np-color-on-secondary-container);
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .empty-title {
    margin: 0;
    font-size: 1.1rem;
    font-weight: 600;
    color: var(--np-color-on-surface);
  }

  .room-card-wrapper {
    cursor: pointer;
    transition: transform var(--np-motion-expressive-fast-spatial, 200ms ease);
    outline: none;
    border-radius: var(--np-shape-corner-large, 16px);
  }

  .room-card-wrapper:hover {
    transform: translateY(-2px);
  }

  .room-card-wrapper:focus-visible {
    box-shadow: 0 0 0 3px var(--np-color-primary);
  }

  .room-card-body {
    padding: 18px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .room-card-top {
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .room-avatar {
    width: 44px;
    height: 44px;
    border-radius: var(--np-shape-corner-medium);
    background: var(--np-color-primary-container);
    color: var(--np-color-on-primary-container);
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
  }

  .room-title-group {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .room-card-name {
    margin: 0;
    font-size: 1.15rem;
    font-weight: 700;
    color: var(--np-color-on-surface);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .room-meta-chips {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }

  .room-id-chip {
    font-size: 0.75rem;
    color: var(--np-color-on-surface-variant);
    font-family: monospace;
  }

  .room-owner-chip {
    font-size: 0.72rem;
    padding: 1px 6px;
    border-radius: var(--np-shape-corner-full);
    background: var(--np-color-surface-container-high);
    color: var(--np-color-on-surface-variant);
    font-family: monospace;
  }

  .room-card-actions {
    margin-top: 4px;
    display: flex;
    justify-content: flex-end;
  }

  .fab-container {
    position: fixed;
    right: 32px;
    bottom: 32px;
    z-index: 100;
  }

  .hidden-file-input {
    display: none;
  }

  .error-banner {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 12px 14px;
    border-radius: var(--np-shape-corner-medium);
    background: var(--np-color-error-container);
    color: var(--np-color-on-error-container);
    font-size: 0.875rem;
    line-height: 1.4;
  }

  .dialog-form {
    display: flex;
    flex-direction: column;
    gap: 14px;
    min-width: min(84vw, 28rem);
  }

  :global(.dialog-text-field) {
    width: 100%;
  }

  .zip-import-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }

  .zip-import-label {
    font-size: 0.85rem;
    color: var(--np-color-on-surface-variant);
  }

  .delete-confirm-prompt {
    margin: 0;
    font-size: 0.9rem;
    line-height: 1.6;
    color: var(--np-color-on-surface);
  }

  .delete-confirm-target {
    display: inline-block;
    margin-inline-start: 4px;
    padding: 2px 8px;
    border-radius: var(--np-shape-corner-small);
    background: var(--np-color-surface-container-highest);
    color: var(--np-color-on-surface);
    font-family: monospace;
    font-size: 0.88rem;
    user-select: all;
  }

  :global(.destructive-confirm-btn) {
    --np-button-container-color: var(--np-color-error);
    --np-button-label-text-color: var(--np-color-on-error);
  }
</style>
