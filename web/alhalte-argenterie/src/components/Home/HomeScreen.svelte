<script lang="ts">
  import { onMount } from 'svelte';
  import {
    Button,
    Card,
    Dialog,
    Divider,
    IconButton,
    LinearProgress,
    SegmentedButton,
    TextField,
  } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import logoBlack from '../../../assets/logo-black.png';
  import logoWhite from '../../../assets/logo-white.png';
  import { AlhalteApi, AlhalteApiError } from '../../lib/api';
  import {
    buildDefaultRoomZip,
    inspectRoomZipAccounts,
    remapRoomZipAccounts,
  } from '../../lib/orfevre';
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

  interface Props {
    api?: AlhalteApi;
    onNavigateRoom?: (roomId: string) => void;
  }

  let { api = new AlhalteApi(), onNavigateRoom }: Props = $props();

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
  let newRoomName = $state('');
  let joinRoomInput = $state('');
  let roomError = $state<string | null>(null);

  const USERNAME_REGEX = /^[a-z0-9_]{3,32}$/;

  const usernameIssues = $derived.by(() => {
    const trimmed = username.trim();
    if (!trimmed) return [];
    if (!USERNAME_REGEX.test(trimmed)) {
      return [{ message: '半角小文字英数字とアンダースコア（3〜32文字）で入力してください' }];
    }
    return [];
  });

  function navigateToRoom(roomId: string): void {
    const cleanId = extractRoomId(roomId);
    if (!cleanId) return;
    if (onNavigateRoom) {
      onNavigateRoom(cleanId);
    } else if (typeof window !== 'undefined') {
      window.location.assign(`/banquette/${encodeURIComponent(cleanId)}`);
    }
  }

  function extractRoomId(raw: string): string {
    const trimmed = raw.trim();
    if (!trimmed) return '';
    const match = /\/banquette\/([a-fA-F0-9]+)/.exec(trimmed);
    if (match) return match[1].toLowerCase();
    return trimmed.toLowerCase();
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

  async function handleLogout(): Promise<void> {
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

  // Room ZIP Import / Cross-Instance Migration state
  let importZipInput = $state<HTMLInputElement | undefined>(undefined);
  let importDialogOpen = $state(false);
  let pendingZipBytes = $state<Uint8Array | null>(null);
  let pendingZipName = $state('');
  let zipAccountEntries = $state<
    Array<{
      oldId: string;
      oldName: string;
      targetId: string;
      targetLabel: string;
      lookupInput: string;
      lookupError: string | null;
      mode: 'self' | 'lookup' | 'keep' | 'remove';
    }>
  >([]);
  let importError = $state<string | null>(null);

  async function handleCreateRoom(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    if (!currentUser) return;
    busy = true;
    roomError = null;
    const title = newRoomName.trim() || '新しい部屋';
    try {
      let roomId: string;
      try {
        const zipBytes = await buildDefaultRoomZip(currentUser.user_id, title);
        const res = await api.importRoom(zipBytes);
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
      navigateToRoom(roomId);
    } catch (err) {
      if (err instanceof AlhalteApiError && err.status === 403) {
        roomError = '部屋の作成が許可されていません（room-policy = private）';
      } else {
        roomError = err instanceof Error ? err.message : '部屋の作成に失敗しました';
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

    roomError = null;
    importError = null;
    try {
      const buf = await file.arrayBuffer();
      const bytes = new Uint8Array(buf);
      const accounts = await inspectRoomZipAccounts(bytes);
      const entries = Object.entries(accounts);
      pendingZipBytes = bytes;
      pendingZipName = file.name;
      const selfId = currentUser.user_id.toLowerCase();
      zipAccountEntries = entries.map(([oldId, oldName], idx) => {
        const isSelf = oldId.toLowerCase() === selfId;
        const autoSelf = isSelf || idx === 0;
        return {
          oldId,
          oldName: oldName || oldId.slice(0, 8),
          targetId: autoSelf ? selfId : oldId,
          targetLabel: autoSelf ? `${currentUser.dispname} (@${currentUser.username})` : '',
          lookupInput: '',
          lookupError: null,
          mode: autoSelf ? 'self' : 'keep',
        };
      });
      if (zipAccountEntries.length === 0) {
        await executeZipImport();
      } else {
        importDialogOpen = true;
      }
    } catch (err) {
      roomError = err instanceof Error ? err.message : '部屋 ZIP の読み込みに失敗しました';
    }
  }

  async function lookupMigrationUser(index: number): Promise<void> {
    const row = zipAccountEntries[index];
    if (!row) return;
    const uname = row.lookupInput.trim().replace(/^@/, '');
    if (!uname) return;
    row.lookupError = null;
    try {
      const found = await api.lookupUser(uname);
      row.mode = 'lookup';
      row.targetId = found.user_id.toLowerCase();
      row.targetLabel = `${found.dispname} (@${found.username})`;
    } catch {
      row.lookupError = `@${uname} が見つかりませんでした`;
    }
  }

  async function executeZipImport(): Promise<void> {
    if (!pendingZipBytes || !currentUser) return;
    busy = true;
    importError = null;
    try {
      const mapping: Record<string, string> = {};
      for (const row of zipAccountEntries) {
        if (row.mode === 'self') {
          mapping[row.oldId] = currentUser.user_id.toLowerCase();
        } else if (row.mode === 'lookup' && row.targetId) {
          mapping[row.oldId] = row.targetId;
        } else if (row.mode === 'remove') {
          mapping[row.oldId] = '';
        }
      }
      const remapped = await remapRoomZipAccounts(
        pendingZipBytes,
        mapping,
        currentUser.user_id.toLowerCase(),
      );
      const { room_id } = await api.importRoom(remapped);
      importDialogOpen = false;
      pendingZipBytes = null;
      navigateToRoom(room_id);
    } catch (err) {
      importError = err instanceof Error ? err.message : '部屋のインポートに失敗しました';
    } finally {
      busy = false;
    }
  }

  function handleJoinById(event: SubmitEvent): void {
    event.preventDefault();
    const id = extractRoomId(joinRoomInput);
    if (!id) {
      roomError = '部屋 ID を入力してください';
      return;
    }
    roomError = null;
    navigateToRoom(id);
  }
</script>

<main class="home-root">
  <div class="home-shell">
    <header class="home-header">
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
    {:else if !currentUser}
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
    {:else}
      <div class="logged-in-grid">
        <!-- User Profile Bar -->
        <Card variant="filled" class="home-card">
          <div class="user-bar">
            <div class="user-identity">
              {#if currentUser.icon}
                <img
                  class="avatar-preview"
                  src={api.downloadUrl(currentUser.icon)}
                  alt={currentUser.dispname}
                />
              {:else}
                <div class="avatar-fallback">
                  {(currentUser.dispname || currentUser.username).slice(0, 1).toUpperCase()}
                </div>
              {/if}
              <div class="user-meta">
                <span class="user-dispname">{currentUser.dispname}</span>
                <span class="user-handle">@{currentUser.username}</span>
              </div>
            </div>
            <Button type="button" variant="outlined" disabled={busy} onclick={handleLogout}>
              {#snippet start()}<Icon>logout</Icon>{/snippet}
              ログアウト
            </Button>
          </div>
        </Card>

        <!-- Create Room & Direct Join -->
        <Card variant="elevated" class="home-card">
          <div class="card-stack">
            <h2 class="section-title">部屋を作成・参加</h2>

            <form class="inline-form" onsubmit={handleCreateRoom}>
              <div class="grow-field">
                <TextField
                  label="新しい部屋の名前（任意）"
                  variant="outlined"
                  bind:value={newRoomName}
                  placeholder="例: 狂気山脈 卓1"
                  disabled={busy}
                />
              </div>
              <Button type="submit" variant="filled" disabled={busy}>
                {#snippet start()}<Icon>add</Icon>{/snippet}
                新しい部屋を作成
              </Button>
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
            </form>

            <Divider />

            <form class="inline-form" onsubmit={handleJoinById}>
              <div class="grow-field">
                <TextField
                  label="部屋 ID で参加"
                  variant="outlined"
                  bind:value={joinRoomInput}
                  placeholder="部屋 ID（32桁の16進数）または URL"
                  disabled={busy}
                />
              </div>
              <Button type="submit" variant="tonal" disabled={busy || !joinRoomInput.trim()}>
                {#snippet start()}<Icon>meeting_room</Icon>{/snippet}
                参加
              </Button>
            </form>

            {#if roomError}
              <div class="error-banner" role="alert">
                <Icon>error</Icon>
                <span>{roomError}</span>
              </div>
            {/if}
          </div>
        </Card>

        <!-- Owned Rooms -->
        <Card variant="outlined" class="home-card">
          <div class="card-stack">
            <div class="section-header-row">
              <h2 class="section-title">所有している部屋</h2>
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

            {#if roomsLoading}
              <LinearProgress indeterminate />
            {:else if ownedRooms.length === 0}
              <p class="muted">まだ作成した部屋がありません。</p>
            {:else}
              <div class="room-cards-grid">
                {#each ownedRooms as room (room.room_id)}
                  <Card
                    variant="outlined"
                    class="room-item-card"
                    headline={room.room_meta || '名称未設定の部屋'}
                    supportingText={room.room_id}
                    onclick={() => navigateToRoom(room.room_id)}
                  >
                    <div class="room-card-footer">
                      <span class="room-open-hint">部屋を開く</span>
                      <Icon>arrow_forward</Icon>
                    </div>
                  </Card>
                {/each}
              </div>
            {/if}
          </div>
        </Card>
      </div>
    {/if}
  </div>

  <Dialog bind:open={importDialogOpen} headline="部屋 ZIP のインポート・アカウント移管">
    <div class="import-dialog-body">
      <p class="muted">
        <strong>{pendingZipName}</strong> に含まれるアカウント ID の割り当てを確認してください（作成者の管理者権限は自動で担保されます）。
      </p>

      {#each zipAccountEntries as row, idx (row.oldId)}
        <div class="import-account-row">
          <div class="import-account-source">
            <span class="user-dispname">{row.oldName}</span>
            <span class="user-handle">{row.oldId}</span>
          </div>

          <div class="import-account-actions">
            <Button
              type="button"
              size="s"
              variant={row.mode === 'self' ? 'tonal' : 'outlined'}
              onclick={() => {
                if (!currentUser) return;
                row.mode = 'self';
                row.targetId = currentUser.user_id.toLowerCase();
                row.targetLabel = `${currentUser.dispname} (@${currentUser.username})`;
                row.lookupError = null;
              }}
            >
              自分に割り当て
            </Button>
            <Button
              type="button"
              size="s"
              variant={row.mode === 'keep' ? 'tonal' : 'outlined'}
              onclick={() => {
                row.mode = 'keep';
                row.targetId = row.oldId;
                row.targetLabel = '';
                row.lookupError = null;
              }}
            >
              そのまま
            </Button>
            <Button
              type="button"
              size="s"
              variant={row.mode === 'remove' ? 'tonal' : 'outlined'}
              onclick={() => {
                row.mode = 'remove';
                row.targetId = '';
                row.targetLabel = '';
                row.lookupError = null;
              }}
            >
              権限から除外
            </Button>
          </div>

          <div class="import-lookup-row">
            <TextField
              label="別ユーザーに差し替え"
              prefixText="@"
              variant="outlined"
              bind:value={row.lookupInput}
              placeholder="username"
              disabled={busy}
            />
            <Button
              type="button"
              size="s"
              variant="tonal"
              disabled={busy || !row.lookupInput.trim()}
              onclick={() => void lookupMigrationUser(idx)}
            >
              検索
            </Button>
          </div>

          {#if row.mode === 'lookup' && row.targetLabel}
            <span class="helper-caption">割り当て先: {row.targetLabel}</span>
          {:else if row.mode === 'self' && row.targetLabel}
            <span class="helper-caption">割り当て先: {row.targetLabel}</span>
          {/if}
          {#if row.lookupError}
            <span class="import-row-error">{row.lookupError}</span>
          {/if}
        </div>
      {/each}

      {#if importError}
        <div class="error-banner" role="alert">
          <Icon>error</Icon>
          <span>{importError}</span>
        </div>
      {/if}
    </div>
    {#snippet actions()}
      <Button
        type="button"
        variant="outlined"
        disabled={busy}
        onclick={() => {
          importDialogOpen = false;
          pendingZipBytes = null;
        }}
      >
        キャンセル
      </Button>
      <Button
        type="button"
        variant="filled"
        disabled={busy}
        onclick={() => void executeZipImport()}
      >
        インポートして作成
      </Button>
    {/snippet}
  </Dialog>
</main>

<style>
  .home-root {
    min-height: 100dvh;
    background: var(--np-color-background);
    color: var(--np-color-on-background);
    display: flex;
    justify-content: center;
    padding: 2rem 1rem 4rem;
    box-sizing: border-box;
  }

  .home-shell {
    width: 100%;
    max-width: 44rem;
    display: flex;
    flex-direction: column;
    gap: 1.5rem;
  }

  .home-header {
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
  .avatar-placeholder,
  .avatar-fallback {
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

  .import-dialog-body {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    min-width: min(84vw, 32rem);
    max-height: 60vh;
    overflow-y: auto;
  }

  .import-account-row {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    padding: 0.75rem;
    border-radius: var(--np-shape-corner-medium);
    background: var(--np-color-surface-container-low);
    border: 1px solid var(--np-color-outline-variant);
  }

  .import-account-source {
    display: flex;
    flex-direction: column;
    gap: 0.125rem;
  }

  .import-account-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.375rem;
  }

  .import-lookup-row {
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }

  .import-row-error {
    font-size: 0.75rem;
    color: var(--np-color-error);
  }

  .form-submit-row {
    display: flex;
    justify-content: flex-end;
  }

  .logged-in-grid {
    display: flex;
    flex-direction: column;
    gap: 1rem;
  }

  .user-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    padding: 1rem 1.25rem;
    flex-wrap: wrap;
  }

  .user-identity {
    display: flex;
    align-items: center;
    gap: 0.75rem;
  }

  .user-meta {
    display: flex;
    flex-direction: column;
  }

  .user-dispname {
    font-size: 1rem;
    font-weight: 600;
    color: var(--np-color-on-surface);
  }

  .user-handle {
    font-size: 0.8125rem;
    color: var(--np-color-on-surface-variant);
  }

  .section-header-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .section-title {
    margin: 0;
    font-size: 1.0625rem;
    font-weight: 600;
    color: var(--np-color-on-surface);
  }

  .inline-form {
    display: flex;
    align-items: flex-start;
    gap: 0.75rem;
    flex-wrap: wrap;
  }

  .grow-field {
    flex: 1 1 14rem;
    display: flex;
    flex-direction: column;
  }

  .room-cards-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(15rem, 1fr));
    gap: 0.75rem;
  }

  :global(.room-item-card) {
    cursor: pointer;
    transition: transform var(--np-motion-expressive-fast-spatial, 180ms ease);
  }

  :global(.room-item-card:hover) {
    transform: translateY(-1px);
  }

  .room-card-footer {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 0.25rem;
    margin-top: 0.5rem;
    color: var(--np-color-primary);
    font-size: 0.875rem;
    font-weight: 500;
  }

  .room-open-hint {
    line-height: 1;
  }
</style>
