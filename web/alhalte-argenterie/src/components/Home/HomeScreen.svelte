<script lang="ts">
  import { onMount } from 'svelte';
  import {
    AppBar,
    Button,
    Card,
    Dialog,
    Divider,
    ExtendedFab,
    IconButton,
    LinearProgress,
    MenuItem,
    SegmentedButton,
    Snackbar,
    TextField,
  } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import logoBlack from '../../../assets/logo-black.png';
  import logoWhite from '../../../assets/logo-white.png';
  import { AlhalteApi, AlhalteApiError } from '../../lib/api';
  import { buildDefaultRoomZip } from '../../lib/orfevre';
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
  } from '../../lib/roomStore.svelte';
  import type { RequirementResponse, RoomSummary, SessionInfo } from '../../lib/types';
  import { usePortrait } from '../../utils/viewport.svelte';
  import AdaptiveMenu from '../ui/AdaptiveMenu.svelte';
  import HomeZipImportDialog from './HomeZipImportDialog.svelte';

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
  let authMode = $state<'login' | 'register'>('login');

  // Auth form fields
  let username = $state('');
  let password = $state('');
  let dispname = $state('');
  let iconBase64 = $state<string | undefined>(undefined);
  let iconPreviewUrl = $state<string | null>(null);
  let iconFileInput = $state<HTMLInputElement | undefined>(undefined);
  let authError = $state<string | null>(null);

  // Logged-in room management fields
  let ownedRooms = $state<RoomSummary[]>([]);
  let roomsLoading = $state(false);
  let roomError = $state<string | null>(null);

  // AppBar account menu state
  let accountAnchorEl = $state<HTMLElement | undefined>(undefined);
  let accountMenuOpen = $state(false);
  let wasAccountMenuOpenOnDown = false;

  // Create room dialog state
  let createDialogOpen = $state(false);
  let newRoomName = $state('');
  let createError = $state<string | null>(null);
  let importZipInput = $state<HTMLInputElement | undefined>(undefined);
  let zipImportDialog = $state<ReturnType<typeof HomeZipImportDialog> | undefined>(undefined);

  // Join by ID / URL dialog state
  let joinDialogOpen = $state(false);
  let joinRoomInput = $state('');
  let joinError = $state<string | null>(null);

  // Safe room deletion dialog state
  let deleteDialogOpen = $state(false);
  let deleteTargetRoom = $state<RoomSummary | null>(null);
  let deleteConfirmInput = $state('');
  let deletingRoom = $state(false);
  let deleteError = $state<string | null>(null);

  // Toast snackbar state
  let toastOpen = $state(false);
  let toastMessage = $state('');

  const USERNAME_REGEX = /^[a-z0-9_]{3,32}$/;

  const usernameIssues = $derived.by(() => {
    const trimmed = username.trim();
    if (!trimmed) return [];
    if (!USERNAME_REGEX.test(trimmed)) {
      return [{ message: '半角小文字英数字とアンダースコア（3〜32文字）で入力してください' }];
    }
    return [];
  });

  const deleteRoomLabel = $derived(
    deleteTargetRoom ? deleteTargetRoom.room_meta.trim() || deleteTargetRoom.room_id.slice(0, 8) : '',
  );

  const expectedDeleteConfirm = $derived(
    currentUser && deleteTargetRoom ? `${currentUser.username}/${deleteRoomLabel}` : '',
  );

  function showToast(message: string): void {
    toastMessage = message;
    toastOpen = true;
  }

  function roomDisplayName(room: RoomSummary): string {
    return room.room_meta.trim() || '名称未設定の部屋';
  }

  function extractRoomId(raw: string): string {
    const trimmed = raw.trim();
    if (!trimmed) return '';
    const match = /\/banquette\/([a-fA-F0-9]+)/.exec(trimmed);
    if (match) return match[1].toLowerCase();
    return trimmed.toLowerCase();
  }

  function navigateToRoom(roomId: string): void {
    const cleanId = extractRoomId(roomId);
    if (!cleanId) return;
    if (onNavigateRoom) {
      onNavigateRoom(cleanId);
    } else if (typeof window !== 'undefined') {
      window.location.assign(`/banquette/${encodeURIComponent(cleanId)}`);
    }
  }

  async function encodeIconToWebpBase64(
    file: File,
  ): Promise<{ base64: string; dataUrl: string }> {
    const size = 512;
    const canvas = document.createElement('canvas');
    canvas.width = size;
    canvas.height = size;
    const ctx = canvas.getContext('2d');
    if (!ctx) {
      throw new Error('Canvas 2D context is not available');
    }

    const objectUrl = URL.createObjectURL(file);
    try {
      const img = await new Promise<HTMLImageElement>((resolve, reject) => {
        const el = new Image();
        el.onload = () => resolve(el);
        el.onerror = () => reject(new Error('画像の読み込みに失敗しました'));
        el.src = objectUrl;
      });

      const srcW = img.naturalWidth || img.width || size;
      const srcH = img.naturalHeight || img.height || size;
      const side = Math.min(srcW, srcH);
      const sx = (srcW - side) / 2;
      const sy = (srcH - side) / 2;

      ctx.clearRect(0, 0, size, size);
      ctx.drawImage(img, sx, sy, side, side, 0, 0, size, size);

      const dataUrl = canvas.toDataURL('image/webp', 0.8);
      const commaIdx = dataUrl.indexOf(',');
      const base64 = commaIdx >= 0 ? dataUrl.slice(commaIdx + 1) : dataUrl;
      return { base64, dataUrl };
    } finally {
      URL.revokeObjectURL(objectUrl);
    }
  }

  async function handleIconFileChange(event: Event): Promise<void> {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    authError = null;
    try {
      const { base64, dataUrl } = await encodeIconToWebpBase64(file);
      iconBase64 = base64;
      iconPreviewUrl = dataUrl;
    } catch (err) {
      authError = err instanceof Error ? err.message : 'アイコン画像の変換に失敗しました';
    } finally {
      input.value = '';
    }
  }

  function clearIcon(): void {
    iconBase64 = undefined;
    iconPreviewUrl = null;
  }

  async function refreshOwnedRooms(): Promise<void> {
    roomsLoading = true;
    roomError = null;
    try {
      ownedRooms = await api.listRooms();
    } catch (err) {
      roomError = err instanceof Error ? err.message : '部屋一覧の取得に失敗しました';
    } finally {
      roomsLoading = false;
    }
  }

  async function loadInitialSession(): Promise<void> {
    initializing = true;
    authError = null;
    try {
      const [curResult, reqResult] = await Promise.allSettled([
        api.current(),
        api.getRequirement(),
      ]);

      if (reqResult.status === 'fulfilled') {
        requirement = reqResult.value;
        allowRegister = true;
      } else {
        const reason = reqResult.reason;
        if (reason instanceof AlhalteApiError && reason.status === 403) {
          allowRegister = false;
          authMode = 'login';
        }
      }

      if (curResult.status === 'fulfilled') {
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

  async function handleAuthSubmit(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    authError = null;

    const cleanUser = username.trim();
    if (!USERNAME_REGEX.test(cleanUser)) {
      authError = 'ユーザ名は半角小文字英数字とアンダースコア（3〜32文字）で入力してください';
      return;
    }
    if (!password) {
      authError = 'パスワードを入力してください';
      return;
    }
    if (authMode === 'register' && !dispname.trim()) {
      authError = '表示名を入力してください';
      return;
    }

    busy = true;
    try {
      if (authMode === 'register') {
        if (!allowRegister) {
          authError = '新規アカウント作成は現在無効です';
          return;
        }
        await api.register({
          username: cleanUser,
          password,
          dispname: dispname.trim(),
          ...(iconBase64 ? { icon: iconBase64 } : {}),
        });
      }

      const session = await api.auth(cleanUser, password);
      currentUser = session;
      password = '';
      await refreshOwnedRooms();
    } catch (err) {
      if (err instanceof AlhalteApiError) {
        if (err.status === 401) {
          authError = 'ユーザ名またはパスワードが正しくありません';
        } else if (err.status === 403) {
          authError = 'この操作は許可されていません';
        } else if (err.status === 409) {
          authError = 'このユーザ名は既に使用されています';
        } else {
          authError = err.body || err.message;
        }
      } else {
        authError = err instanceof Error ? err.message : '認証に失敗しました';
      }
    } finally {
      busy = false;
    }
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
      roomError = err instanceof Error ? err.message : 'ログアウトに失敗しました';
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
      (r) => r.manifest_id.toLowerCase().padStart(8, '0') === ROOT_MANIFEST_ID,
    );
    if (!rootRecord) return;

    const parsed = parseManifestRecord(rootRecord);
    const hasLobbyRoomData = parsed.states.some((s) => s.binding === BINDING_LOBBY_ROOMDATA);
    const hasTabletop = parsed.states.some((s) => s.binding === BINDING_SCENE_TABLETOP);
    const hasMainLog = parsed.channels.some((c) => c.binding.startsWith(BINDING_SCENE_LOG_PREFIX));
    const hasLobbyLogs = parsed.channels.some((c) => c.binding.startsWith(BINDING_LOBBY_LOG_PREFIX));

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
      let nextStatePtr = nextStates.reduce((max, s) => Math.max(max, s.ptr), 0) + 1;
      let nextChanPtr = nextChannels.reduce((max, c) => Math.max(max, c.ptr), 0) + 1;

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
          auth: { default: PERM_READ_WRITE, users: uid ? { [uid]: PERM_ALL } : {} },
        });
      }
      if (!hasMainLog) {
        nextChannels.push({
          binding: `${BINDING_SCENE_LOG_PREFIX}シーン`,
          ptr: nextChanPtr++,
          auth: { default: PERM_READ_WRITE, users: uid ? { [uid]: PERM_ALL } : {} },
        });
      }
      if (!hasLobbyLogs) {
        nextChannels.push(
          {
            binding: `${BINDING_LOBBY_LOG_PREFIX}雑談`,
            ptr: nextChanPtr++,
            auth: { default: PERM_READ_WRITE, users: uid ? { [uid]: PERM_ALL } : {} },
          },
          {
            binding: `${BINDING_LOBBY_LOG_PREFIX}情報`,
            ptr: nextChanPtr++,
            auth: { default: PERM_READ_WRITE, users: uid ? { [uid]: PERM_ALL } : {} },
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
      await api.mutateState(roomId, formatAddress64(ROOT_MANIFEST_ID, roomDataPtr), {
        name: title,
        'jargon.presets': JSON.stringify(['coc6', 'cccl', 'aozora']),
        'jargon.custom_tins': JSON.stringify([]),
      });
    }
    if (tabletopPtr > 0) {
      await api.mutateState(roomId, formatAddress64(ROOT_MANIFEST_ID, tabletopPtr), {});
    }
  }

  function openCreateDialog(): void {
    newRoomName = '';
    createError = null;
    createDialogOpen = true;
  }

  async function handleCreateRoom(event?: SubmitEvent): Promise<void> {
    event?.preventDefault();
    if (!currentUser || busy) return;
    busy = true;
    createError = null;
    const title = newRoomName.trim() || '新しい部屋';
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
          await initializeLobbyManifestIfNeeded(roomId, title, currentUser.user_id);
        } catch {
          // Non-fatal in minimal mock
        }
      }
      createDialogOpen = false;
      navigateToRoom(roomId);
    } catch (err) {
      if (err instanceof AlhalteApiError && err.status === 403) {
        createError = '部屋の作成が許可されていません（room-policy = private）';
      } else {
        createError = err instanceof Error ? err.message : '部屋の作成に失敗しました';
      }
    } finally {
      busy = false;
    }
  }

  async function handleZipFileSelected(event: Event): Promise<void> {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (!file || !currentUser) return;
    createDialogOpen = false;
    roomError = null;
    await zipImportDialog?.startFromFile(file);
  }

  function openJoinDialog(): void {
    joinRoomInput = '';
    joinError = null;
    joinDialogOpen = true;
  }

  function handleJoinById(event?: SubmitEvent): void {
    event?.preventDefault();
    const id = extractRoomId(joinRoomInput);
    if (!id) {
      joinError = '部屋 ID または URL を入力してください';
      return;
    }
    joinError = null;
    joinDialogOpen = false;
    navigateToRoom(id);
  }

  function openDeleteDialog(room: RoomSummary): void {
    deleteTargetRoom = room;
    deleteConfirmInput = '';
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
      deleteConfirmInput = '';
      showToast(`「${label}」を削除しました`);
    } catch (err) {
      if (err instanceof AlhalteApiError) {
        deleteError = err.body || err.message;
      } else {
        deleteError = err instanceof Error ? err.message : '部屋の削除に失敗しました';
      }
    } finally {
      deletingRoom = false;
    }
  }
</script>

{#snippet appBarLeading()}
  <div class="brand-emblem" aria-hidden="true">
    <Icon>castle</Icon>
  </div>
{/snippet}

{#snippet appBarTrailing()}
  {#if currentUser}
    <div class="home-account-controls">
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
            class="appbar-avatar-img"
            src={api.downloadUrl(currentUser.icon)}
            alt={currentUser.dispname}
          />
        {:else}
          <span class="appbar-avatar-fallback" aria-hidden="true">
            {(currentUser.dispname || currentUser.username).slice(0, 1).toUpperCase()}
          </span>
        {/if}
      </IconButton>
    </div>
  {/if}
{/snippet}

{#snippet fabAddIcon()}
  <Icon>add</Icon>
{/snippet}

{#if initializing || !currentUser}
  <main class="auth-root">
    <div class="auth-shell">
      <header class="auth-header">
        <div class="logo-wrap">
          <img class="logo logo-light" src={logoBlack} alt="Alhalte Argenterie" />
          <img class="logo logo-dark" src={logoWhite} alt="Alhalte Argenterie" />
        </div>
        <p class="subtitle">シーンを第一級概念として扱うセルフホスト型 VTT</p>
      </header>

      {#if initializing}
        <Card variant="elevated" class="home-card">
          <div class="loading-box">
            <LinearProgress indeterminate />
            <span class="muted">セッションを確認中...</span>
          </div>
        </Card>
      {:else}
        <Card variant="elevated" class="home-card">
          <div class="card-stack">
            <SegmentedButton
              name="home-auth-mode"
              bind:group={authMode}
              options={[
                { value: 'login', label: 'ログイン' },
                {
                  value: 'register',
                  label: 'アカウント作成',
                  disabled: !allowRegister,
                },
              ]}
            />

            {#if !allowRegister}
              <p class="policy-note">
                このサーバーでは新規アカウント登録が無効化されています（account-policy = private）。
              </p>
            {/if}

            <form class="auth-form" onsubmit={handleAuthSubmit}>
              <TextField
                label="ユーザ名"
                prefixText="@"
                variant="outlined"
                bind:value={username}
                issues={usernameIssues}
                supportingText={requirement?.login.username ?? '小文字英数字と _（3〜32文字）'}
                autocomplete="username"
                required
                disabled={busy}
              />

              <TextField
                label="パスワード"
                type="password"
                variant="outlined"
                bind:value={password}
                autocomplete={authMode === 'register' ? 'new-password' : 'current-password'}
                required
                disabled={busy}
              />

              {#if authMode === 'register'}
                <TextField
                  label="表示名"
                  variant="outlined"
                  bind:value={dispname}
                  required
                  disabled={busy}
                />

                <div class="icon-upload-row">
                  <div class="icon-preview-box">
                    {#if iconPreviewUrl}
                      <img class="avatar-preview" src={iconPreviewUrl} alt="アイコンプレビュー" />
                    {:else}
                      <div class="avatar-placeholder">
                        <Icon>account_circle</Icon>
                      </div>
                    {/if}
                  </div>
                  <div class="icon-upload-actions">
                    <input
                      bind:this={iconFileInput}
                      type="file"
                      accept="image/*"
                      class="hidden-file-input"
                      onchange={handleIconFileChange}
                    />
                    <Button
                      type="button"
                      variant="tonal"
                      disabled={busy}
                      onclick={() => iconFileInput?.click()}
                    >
                      {#snippet start()}<Icon>upload</Icon>{/snippet}
                      アイコンを選択（任意）
                    </Button>
                    {#if iconPreviewUrl}
                      <IconButton
                        type="button"
                        variant="text"
                        aria-label="アイコンをクリア"
                        onclick={clearIcon}
                      >
                        <Icon>close</Icon>
                      </IconButton>
                    {/if}
                    <span class="helper-caption">512×512 WebP (品質 0.8) に変換されます</span>
                  </div>
                </div>
              {/if}

              {#if authError}
                <div class="error-banner" role="alert">
                  <Icon>error</Icon>
                  <span>{authError}</span>
                </div>
              {/if}

              <div class="form-submit-row">
                <Button type="submit" variant="filled" disabled={busy}>
                  {#snippet start()}
                    <Icon>{authMode === 'register' ? 'person_add' : 'login'}</Icon>
                  {/snippet}
                  {authMode === 'register' ? 'アカウントを作成してログイン' : 'ログイン'}
                </Button>
              </div>
            </form>
          </div>
        </Card>
      {/if}
    </div>
  </main>
{:else}
  <div class="home-container" data-testid="home-screen">
    <AppBar
      variant="small"
      headline="Alhalte"
      subtitle="Self-Hosted TRPG Virtual Tabletop"
      leading={appBarLeading}
      trailing={appBarTrailing}
    />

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
        <div class="section-actions">
          <Button type="button" variant="tonal" size="s" onclick={openJoinDialog}>
            {#snippet start()}<Icon>meeting_room</Icon>{/snippet}
            部屋 ID で参加
          </Button>
          <IconButton
            type="button"
            variant="text"
            aria-label="部屋一覧を更新"
            disabled={roomsLoading}
            onclick={refreshOwnedRooms}
          >
            <Icon>refresh</Icon>
          </IconButton>
        </div>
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
            <p class="empty-subtext">
              右下の「部屋の新規作成」ボタンから新しい部屋を作成するか、「部屋 ID で参加」から招待された部屋に入室してください。
            </p>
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
                if (e.key === 'Enter' || e.key === ' ') {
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
                        <span class="room-id-chip">ID: {room.room_id.slice(0, 8)}</span>
                        <span class="room-owner-chip">@{currentUser.username}</span>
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
      options={{ offset: 6, estimatedWidth: 220, estimatedHeight: 160 }}
    >
      <div class="account-menu-header">
        <span class="account-menu-dispname">{currentUser.dispname}</span>
        <span class="account-menu-username">@{currentUser.username}</span>
      </div>
      <Divider />
      <MenuItem onclick={handleLogout}>
        {#snippet start()}
          <Icon>logout</Icon>
        {/snippet}
        ログアウト
      </MenuItem>
    </AdaptiveMenu>

    <!-- Create Room Dialog -->
    <Dialog bind:open={createDialogOpen} headline="部屋の作成">
      <form class="dialog-form" onsubmit={handleCreateRoom}>
        <TextField
          variant="outlined"
          label="ルーム名"
          placeholder="例: 狂気山脈 卓1"
          bind:value={newRoomName}
          disabled={busy}
          class="dialog-text-field"
        />

        <Divider />

        <div class="zip-import-row">
          <span class="zip-import-label">バックアップやテンプレート ZIP から作成・移管</span>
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

    <!-- Join by ID / URL Dialog -->
    <Dialog bind:open={joinDialogOpen} headline="部屋 ID で参加">
      <form class="dialog-form" onsubmit={handleJoinById}>
        <TextField
          variant="outlined"
          label="部屋 ID または URL"
          placeholder="32桁の16進数 または /banquette/..."
          bind:value={joinRoomInput}
          class="dialog-text-field"
        />
        {#if joinError}
          <div class="error-banner" role="alert">
            <Icon>error</Icon>
            <span>{joinError}</span>
          </div>
        {/if}
      </form>
      {#snippet actions()}
        <Button
          type="button"
          variant="outlined"
          onclick={() => {
            joinDialogOpen = false;
          }}
        >
          キャンセル
        </Button>
        <Button
          type="button"
          variant="filled"
          disabled={!joinRoomInput.trim()}
          onclick={() => handleJoinById()}
        >
          参加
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
          deleteConfirmInput = '';
          deleteError = null;
        }
      }}
    >
      <div class="dialog-form">
        <div class="error-banner" role="alert">
          <Icon>warning</Icon>
          <span>
            この操作は取り消せません。部屋のログ・シーン・状態データがすべて完全に削除されます。
          </span>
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
          disabled={deletingRoom || !expectedDeleteConfirm || deleteConfirmInput !== expectedDeleteConfirm}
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
    :global(:root:not([data-theme='light'])) .logo-light {
      display: none;
    }
    :global(:root:not([data-theme='light'])) .logo-dark {
      display: block;
    }
  }

  :global(:root[data-theme='dark']) .logo-light {
    display: none;
  }
  :global(:root[data-theme='dark']) .logo-dark {
    display: block;
  }
  :global(:root[data-theme='light']) .logo-light {
    display: block;
  }
  :global(:root[data-theme='light']) .logo-dark {
    display: none;
  }

  /* Unauthenticated Login / Register view */
  .auth-root {
    min-height: 100dvh;
    background: var(--np-color-background);
    color: var(--np-color-on-background);
    display: flex;
    justify-content: center;
    padding: 2rem 1rem 4rem;
    box-sizing: border-box;
  }

  .auth-shell {
    width: 100%;
    max-width: 44rem;
    display: flex;
    flex-direction: column;
    gap: 1.5rem;
  }

  .auth-header {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.5rem;
    padding-top: 1rem;
  }

  .logo-wrap {
    display: flex;
    justify-content: center;
  }

  .logo {
    max-width: min(22rem, 80vw);
    height: auto;
    object-fit: contain;
  }

  .subtitle {
    margin: 0;
    font-size: 0.9375rem;
    color: var(--np-color-on-surface-variant);
    text-align: center;
  }

  :global(.home-card) {
    width: 100%;
  }

  .loading-box,
  .card-stack {
    display: flex;
    flex-direction: column;
    gap: 1rem;
    padding: 1.25rem;
  }

  .auth-form {
    display: flex;
    flex-direction: column;
    gap: 1rem;
  }

  .policy-note {
    margin: 0;
    padding: 0.75rem 1rem;
    border-radius: var(--np-shape-corner-medium);
    background: var(--np-color-surface-container-highest);
    color: var(--np-color-on-surface-variant);
    font-size: 0.875rem;
  }

  .icon-upload-row {
    display: flex;
    align-items: center;
    gap: 1rem;
    flex-wrap: wrap;
  }

  .icon-preview-box {
    flex: none;
  }

  .avatar-preview,
  .avatar-placeholder {
    width: 3rem;
    height: 3rem;
    border-radius: var(--np-shape-corner-full);
    object-fit: cover;
    display: flex;
    align-items: center;
    justify-content: center;
    background: var(--np-color-primary-container);
    color: var(--np-color-on-primary-container);
    font-weight: 600;
    font-size: 1.125rem;
  }

  .icon-upload-actions {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;
  }

  .hidden-file-input {
    display: none;
  }

  .helper-caption,
  .muted {
    margin: 0;
    font-size: 0.8125rem;
    color: var(--np-color-on-surface-variant);
  }

  .form-submit-row {
    display: flex;
    justify-content: flex-end;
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

  .brand-emblem {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 40px;
    height: 40px;
    margin-inline-start: 8px;
    border-radius: var(--np-shape-corner-medium);
    background: var(--np-color-primary-container);
    color: var(--np-color-on-primary-container);
  }

  .home-account-controls {
    display: flex;
    align-items: center;
    padding-inline-end: 8px;
  }

  .appbar-avatar-img,
  .appbar-avatar-fallback {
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
    padding: 20px 24px 112px;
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

  .section-actions {
    display: flex;
    align-items: center;
    gap: 8px;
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

  .empty-subtext {
    margin: 0;
    max-width: 460px;
    font-size: 0.88rem;
    line-height: 1.5;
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
