<script lang="ts">
  import { onMount } from "svelte";
  import {
    Button,
    Card,
    Dialog,
    Divider,
    FabMenu,
    FabMenuItem,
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
  import {
    computeMaxRecentRoomsForTwoRows,
    loadRecentRooms,
    removeRecentRoom,
    type RecentRoomEntry,
  } from "../../lib/localCache";
  import { buildDefaultRoomZip } from "../../lib/orfevre";
  import {
    parseRoomMeta,
    resolveAssetUrl,
    serializeRoomMeta,
  } from "../../lib/resolvers";
  import type {
    RequirementResponse,
    RoomSummary,
    SessionInfo,
  } from "../../lib/types";
  import { createPopoverToggle } from "../../utils/menuPosition";
  import { usePortrait } from "../../utils/viewport.svelte";
  import AdaptiveMenu from "../ui/AdaptiveMenu.svelte";
  import EntityAvatar from "../ui/EntityAvatar.svelte";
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
  let recentRooms = $state<RecentRoomEntry[]>(loadRecentRooms());
  let recentGridEl = $state<HTMLElement | undefined>(undefined);
  let recentGridWidth = $state(0);
  let roomsLoading = $state(false);
  let roomError = $state<string | null>(null);

  // Topbar account menu & settings dialog state
  let accountAnchorEl = $state<HTMLElement | undefined>(undefined);
  let accountMenuOpen = $state(false);
  const accountMenuToggle = createPopoverToggle(
    () => accountMenuOpen,
    (next) => {
      accountMenuOpen = next;
    },
  );
  let accountSettingsOpen = $state(false);

  // Create room FAB menu & dialog state
  let fabMenuOpen = $state(false);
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

  const ownedRoomMap = $derived(
    new Map(ownedRooms.map((room) => [room.room_id, room])),
  );

  const maxRecentRooms = $derived(
    computeMaxRecentRoomsForTwoRows(recentGridWidth),
  );

  const visibleRecentRooms = $derived.by(() =>
    recentRooms.slice(0, maxRecentRooms).map((entry) => {
      const owned = ownedRoomMap.get(entry.roomId);
      if (!owned) return entry;
      const meta = parseRoomMeta(owned.room_meta);
      return {
        ...entry,
        name: meta.name || entry.name,
        thumbnail: meta.thumbnail || entry.thumbnail,
      };
    }),
  );

  $effect(() => {
    const el = recentGridEl;
    if (!el) return;
    const syncWidth = () => {
      recentGridWidth = el.clientWidth;
    };
    syncWidth();
    if (typeof ResizeObserver !== "undefined") {
      const ro = new ResizeObserver(syncWidth);
      ro.observe(el);
      return () => ro.disconnect();
    }
    if (typeof window !== "undefined") {
      window.addEventListener("resize", syncWidth);
      return () => window.removeEventListener("resize", syncWidth);
    }
  });

  const deleteRoomLabel = $derived(
    deleteTargetRoom
      ? parseRoomMeta(deleteTargetRoom.room_meta).name || deleteTargetRoom.room_id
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
    return parseRoomMeta(room.room_meta).name || "名称未設定の部屋";
  }

  function roomThumbnailUrl(room: RoomSummary): string {
    const thumb = parseRoomMeta(room.room_meta).thumbnail;
    return thumb ? resolveAssetUrl(thumb, api) : "";
  }

  function navigateToRoom(roomId: string): void {
    const cleanId = roomId.trim();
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
    recentRooms = loadRecentRooms();
    void loadInitialSession();
  });

  async function handleAuthenticated(session: SessionInfo): Promise<void> {
    currentUser = session;
    await refreshOwnedRooms();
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
    const roomMeta = serializeRoomMeta({ name: title });
    try {
      const zipBytes = await buildDefaultRoomZip(currentUser.user_id, title);
      const res = await api.importRoom(zipBytes, roomMeta);
      createDialogOpen = false;
      navigateToRoom(res.room_id);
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
      recentRooms = removeRecentRoom(target.room_id);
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

{#snippet fabZipIcon()}
  <Icon>folder_zip</Icon>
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
        onpointerdown={accountMenuToggle.onpointerdown}
        onclick={accountMenuToggle.toggle}
      >
        <span class="topbar-avatar-slot">
          <EntityAvatar
            src={currentUser.icon ? api.downloadUrl(currentUser.icon) : ""}
            alt={currentUser.dispname}
          />
        </span>
      </IconButton>
    </header>

    <div class="home-content-wrapper">
      <!-- Expressive Hero Banner -->
      <section class="hero-banner" data-testid="home-hero-banner">
        <div class="hero-brand">
          <img class="hero-logo alht-logo-light" src={logoBlack} alt="Alhalte" />
          <img class="hero-logo alht-logo-dark" src={logoWhite} alt="Alhalte" />
          <div class="hero-underline" aria-hidden="true"></div>
        </div>
      </section>

      {#if visibleRecentRooms.length > 0}
        <div class="section-header-row">
          <h2 class="section-heading">最近訪れた部屋</h2>
        </div>

        <section
          class="rooms-grid"
          bind:this={recentGridEl}
          data-testid="recent-rooms-list"
          aria-label="最近訪れた部屋"
        >
          {#each visibleRecentRooms as room (room.roomId)}
            {@const thumbUrl = room.thumbnail
              ? resolveAssetUrl(room.thumbnail, api)
              : ""}
            <Card
              variant="outlined"
              class="room-card alht-media-card"
              data-testid="recent-room-card-{room.roomId}"
              aria-label={room.name}
              onclick={() => navigateToRoom(room.roomId)}
            >
              {#if thumbUrl}
                <img
                  class="room-card-thumb"
                  src={thumbUrl}
                  alt=""
                  loading="lazy"
                  draggable="false"
                />
              {:else}
                <div class="room-card-placeholder" aria-hidden="true"></div>
              {/if}

              <div class="room-card-overlay">
                <h3 class="room-card-name" title={room.name}>{room.name}</h3>
              </div>
            </Card>
          {/each}
        </section>
      {/if}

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
            {@const displayName = roomDisplayName(room)}
            {@const thumbUrl = roomThumbnailUrl(room)}
            <Card
              variant="outlined"
              class="room-card alht-media-card"
              data-testid="room-card-{room.room_id}"
              aria-label={displayName}
              onclick={() => navigateToRoom(room.room_id)}
            >
              {#if thumbUrl}
                <img
                  class="room-card-thumb"
                  src={thumbUrl}
                  alt=""
                  loading="lazy"
                  draggable="false"
                />
              {:else}
                <div class="room-card-placeholder" aria-hidden="true"></div>
              {/if}

              <div class="room-card-overlay">
                <h3 class="room-card-name" title={displayName}>{displayName}</h3>
                <div class="room-card-delete-wrap">
                  <IconButton
                    type="button"
                    variant="filled"
                    size="s"
                    width="wide"
                    aria-label="部屋を削除"
                    onclick={(e) => {
                      e.stopPropagation();
                      openDeleteDialog(room);
                    }}
                  >
                    <Icon>delete</Icon>
                  </IconButton>
                </div>
              </div>
            </Card>
          {/each}
        {/if}
      </main>
    </div>

    <input
      bind:this={importZipInput}
      type="file"
      accept=".zip,application/zip"
      class="hidden-file-input"
      onchange={handleZipFileSelected}
    />

    <div class="fab-container">
      <FabMenu
        bind:open={fabMenuOpen}
        variant="primary"
        placement="block-start"
        label="部屋メニュー"
        icon={fabAddIcon}
      >
        <FabMenuItem
          icon={fabAddIcon}
          data-testid="create-room-button"
          onclick={() => {
            fabMenuOpen = false;
            openCreateDialog();
          }}
        >
          新規作成
        </FabMenuItem>
        <FabMenuItem
          icon={fabZipIcon}
          data-testid="import-room-zip-button"
          onclick={() => {
            fabMenuOpen = false;
            importZipInput?.click();
          }}
        >
          zipから読み込み
        </FabMenuItem>
      </FabMenu>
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
          class="alht-destructive-btn"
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

  .topbar-avatar-slot {
    width: 32px;
    height: 32px;
    border-radius: var(--np-shape-corner-full);
    display: inline-flex;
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
    grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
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

  :global(.room-card) {
    aspect-ratio: 4 / 3;
    width: 100%;
    overflow: hidden;
    position: relative;
    padding: 0;
    user-select: none;
    transition: transform var(--np-motion-expressive-fast-spatial, 200ms ease);
  }

  :global(.room-card:hover) {
    transform: translateY(-2px);
  }

  .room-card-thumb {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
    pointer-events: none;
  }

  .room-card-placeholder {
    width: 100%;
    height: 100%;
    background: linear-gradient(
      145deg,
      var(--np-color-surface-container-high) 0%,
      var(--np-color-surface-container-highest) 100%
    );
  }

  .room-card-overlay {
    position: absolute;
    inset-inline: 0;
    bottom: 0;
    min-height: 48%;
    pointer-events: none;
    display: flex;
    align-items: flex-end;
    justify-content: space-between;
    gap: 0.5rem;
    padding: 0.75rem;
    box-sizing: border-box;
    background: linear-gradient(
      to top,
      color-mix(in srgb, var(--np-color-scrim) 85%, transparent) 0%,
      color-mix(in srgb, var(--np-color-scrim) 38%, transparent) 58%,
      transparent 100%
    );
  }

  .room-card-name {
    margin: 0;
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 1rem;
    font-weight: 600;
    line-height: 1.3;
    padding-bottom: 0.25rem;
    color: light-dark(
      var(--np-color-surface-container-lowest),
      var(--np-color-on-surface)
    );
    text-shadow: 0 1px 2px
      color-mix(in srgb, var(--np-color-scrim) 65%, transparent);
  }

  .room-card-delete-wrap {
    flex: none;
    pointer-events: auto;
  }

  .fab-container {
    position: fixed;
    right: 24px;
    bottom: 24px;
    z-index: 100;
  }

  /* Pin FabMenu popover directly above the fixed FAB so UA [popover] { inset: 0 }
     and CSS Anchor Positioning never collapse or jump the list to top-left (0, 0). */
  .fab-container :global(.np-fab-menu-list) {
    position: fixed !important;
    inset: unset !important;
    top: auto !important;
    left: auto !important;
    right: 16px !important;
    bottom: calc(24px + 3.5rem + 4px) !important;
    margin: 0 !important;
    width: max-content !important;
    max-width: calc(100vw - 32px) !important;
    max-height: calc(100dvh - 7rem) !important;
    position-area: none !important;
    position-try-fallbacks: none !important;
    align-self: unset !important;
    justify-self: unset !important;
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
</style>
