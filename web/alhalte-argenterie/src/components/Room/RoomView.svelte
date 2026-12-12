<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { Button, Dialog, Divider, IconButton, LinearProgress, List, ListItem, MenuItem, Snackbar } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import { AlhalteApi } from '../../lib/api';
  import {
    parseTinMeta,
    resolveCharacterIconUrl,
    resolveCharacterPictureUrl,
    resolveInitial,
  } from '../../lib/resolvers';
  import {
    DEFAULT_BGI_LONG_EDGE,
    DEFAULT_FIELD_ITEM_LONG_EDGE,
    DEFAULT_PIECE_LONG_EDGE,
    measureImageFitSize,
  } from '../../utils/image';
  import {
    ROOT_MANIFEST_ID,
    createRoomStore,
    getScenePieceCharacterIds,
  } from '../../lib/roomStore.svelte';
  import type { BackgroundImage, CharacterView, FieldPanelItem, FieldPieceItem } from '../../lib/types';
  import { useVisualViewport } from '../../utils/viewport.svelte';
  import AccountSettingsDialog from '../Home/AccountSettingsDialog.svelte';
  import AdaptiveMenu from '../ui/AdaptiveMenu.svelte';
  import AssetPickerModal from './AssetPickerModal.svelte';
  import CharacterEditModal from './CharacterEditModal.svelte';
  import CharacterIsland from './CharacterIsland.svelte';
  import FieldPanel from './FieldPanel.svelte';
  import LogPanel, { type CreateTabPayload, type LogPanelSendPayload } from './LogPanel.svelte';
  import NovelLayer from './NovelLayer.svelte';
  import RoomSettingsModal from './RoomSettingsModal.svelte';
  import SceneIsland from './SceneIsland.svelte';
  import SceneMetroPopover from './SceneMetroPopover.svelte';
  import SceneSplitModal, { type SceneSplitConfirmPayload } from './SceneSplitModal.svelte';
  import TabletopIsland from './TabletopIsland.svelte';

  interface Props {
    roomId: string;
    api?: AlhalteApi;
    onNavigateHome?: () => void;
  }

  let { roomId, api = new AlhalteApi(), onNavigateHome }: Props = $props();

  const store = $derived(createRoomStore(roomId, api));
  useVisualViewport();

  let isPortrait = $state(false);
  let logOpen = $state(true);
  let scale = $state(1);
  let panX = $state(0);
  let panY = $state(0);
  let novelFrameHeight = $state(0);

  // Local-only BGM playback controls (not synced to room per spec)
  let bgmVolume = $state(70);
  let bgmMuted = $state(false);
  let audioEl = $state<HTMLAudioElement | undefined>(undefined);

  // Modals & Popovers
  let roomMenuOpen = $state(false);
  let roomMenuAnchorEl = $state<HTMLElement | undefined>(undefined);
  let wasRoomMenuOpenOnDown = false;
  let accountSettingsOpen = $state(false);
  let roomSettingsOpen = $state(false);
  let sceneSplitOpen = $state(false);
  let logMetroOpen = $state(false);
  let logMetroAnchorEl = $state<HTMLElement | undefined>(undefined);
  let characterModalOpen = $state(false);
  let rosterDialogOpen = $state(false);
  let editingCharacter = $state<CharacterView | null>(null);
  let deletingCharacter = $state<CharacterView | null>(null);
  let deleteCharDialogOpen = $state(false);

  // Shared AssetPickerModal target
  type AssetTarget = 'panel' | 'bgi' | 'bgm' | 'attachment' | null;
  let assetPickerOpen = $state(false);
  let assetPickerKind = $state<'all' | 'image' | 'audio'>('all');
  let assetPickerTarget = $state<AssetTarget>(null);

  // Log composer shared state
  let selectedCharacterId = $state<string | null>(null);
  let replyToHead = $state<string | undefined>(undefined);
  let pendingAttachments = $state<string[]>([]);
  let attachmentNames = $state<Record<string, string>>({});
  let loadedAttachmentUserId = $state<string | null>(null);

  let toastMessage = $state<string | null>(null);

  async function refreshAttachmentNames(): Promise<void> {
    if (!store.currentUser) return;
    try {
      const list = await api.listTins();
      const next: Record<string, string> = { ...attachmentNames };
      for (const tin of list) {
        const parsed = parseTinMeta(tin.meta);
        if (parsed.filename) {
          next[tin.tin_id] = parsed.filename;
        } else {
          delete next[tin.tin_id];
        }
      }
      attachmentNames = next;
    } catch {
      // Non-fatal if tin metadata cannot be fetched
    }
  }

  const activeBgmUrl = $derived.by(() => {
    const first = store.activeBgms[0];
    return first ? api.downloadUrl(first.tin) : '';
  });

  const roomUsers = $derived(Object.values(store.userProfiles));
  const placedCharIdSet = $derived(new Set(getScenePieceCharacterIds(store.activeScene)));
  const roomPillLabel = $derived(store.roomName.trim() || 'Alhalte Room');

  function handleRoomPillPointerDown(): void {
    wasRoomMenuOpenOnDown = roomMenuOpen;
  }

  function handleRoomPillClick(): void {
    if (wasRoomMenuOpenOnDown) {
      wasRoomMenuOpenOnDown = false;
      roomMenuOpen = false;
      return;
    }
    wasRoomMenuOpenOnDown = false;
    roomMenuOpen = true;
  }

  $effect(() => {
    if (audioEl) {
      audioEl.volume = bgmMuted ? 0 : Math.max(0, Math.min(1, bgmVolume / 100));
    }
  });

  $effect(() => {
    const s = store;
    void s.initialize();
    return () => {
      s.dispose();
    };
  });

  $effect(() => {
    if (store.characters.length === 0) {
      if (selectedCharacterId !== null) selectedCharacterId = null;
      return;
    }
    if (
      !selectedCharacterId ||
      !store.characters.some((c) => c.manifestId === selectedCharacterId)
    ) {
      selectedCharacterId = store.characters[0].manifestId;
    }
  });

  $effect(() => {
    const uid = store.currentUser?.user_id ?? null;
    if (uid && uid !== loadedAttachmentUserId) {
      loadedAttachmentUserId = uid;
      void refreshAttachmentNames();
    } else if (!uid) {
      loadedAttachmentUserId = null;
    }
  });

  onMount(() => {
    const updateOrientation = () => {
      const portrait = window.innerWidth < window.innerHeight || window.innerWidth < 768;
      if (portrait !== isPortrait) {
        isPortrait = portrait;
        logOpen = !portrait;
      }
    };
    isPortrait = window.innerWidth < window.innerHeight || window.innerWidth < 768;
    logOpen = !isPortrait;
    window.addEventListener('resize', updateOrientation);
    return () => {
      window.removeEventListener('resize', updateOrientation);
    };
  });

  onDestroy(() => {
    store.dispose();
  });

  function showToast(msg: string) {
    toastMessage = msg;
    setTimeout(() => {
      if (toastMessage === msg) toastMessage = null;
    }, 3000);
  }

  function openAssetPicker(target: AssetTarget, kind: 'all' | 'image' | 'audio') {
    assetPickerTarget = target;
    assetPickerKind = kind;
    assetPickerOpen = true;
  }

  async function handleAssetSelected(tinId: string, mimeType: string, fileName?: string) {
    const target = assetPickerTarget;
    assetPickerOpen = false;
    assetPickerTarget = null;
    const sceneId = store.activeSceneId;

    if (fileName) {
      attachmentNames = { ...attachmentNames, [tinId]: fileName };
    }
    void refreshAttachmentNames();

    try {
      if (target === 'panel' && sceneId) {
        const size = await measureImageFitSize(
          api.downloadUrl(tinId),
          DEFAULT_FIELD_ITEM_LONG_EDGE,
          { x: DEFAULT_FIELD_ITEM_LONG_EDGE, y: DEFAULT_FIELD_ITEM_LONG_EDGE },
        );
        await store.addPanel(sceneId, {
          mimetype: mimeType || 'image/webp',
          tin: tinId,
          locked: false,
          size,
          pos: { x: Math.round(-panX + 120), y: Math.round(-panY + 120), z: 1 },
        });
      } else if (target === 'bgi' && sceneId) {
        const size = await measureImageFitSize(
          api.downloadUrl(tinId),
          DEFAULT_BGI_LONG_EDGE,
          { x: DEFAULT_BGI_LONG_EDGE, y: 1080 },
        );
        await store.setBgi(sceneId, {
          mimetype: mimeType || 'image/webp',
          tin: tinId,
          size,
        });
      } else if (target === 'bgm' && sceneId) {
        const id = Math.floor(Math.random() * 0xffffffff)
          .toString(16)
          .padStart(8, '0');
        const resolvedName = fileName?.trim() || attachmentNames[tinId];
        await store.setBgm(sceneId, [
          {
            id,
            mimetype: mimeType || 'audio/opus',
            tin: tinId,
            name: resolvedName || 'BGM',
          },
        ]);
      } else if (target === 'attachment') {
        pendingAttachments = [...pendingAttachments, tinId];
      }
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err));
    }
  }

  async function handlePasteCharacter() {
    if (typeof navigator === 'undefined' || !navigator.clipboard?.readText) {
      editingCharacter = null;
      characterModalOpen = true;
      showToast('クリップボードの読み取りが利用できないため、編集画面から貼り付けてください');
      return;
    }
    try {
      const text = await navigator.clipboard.readText();
      if (!text.trim()) {
        showToast('クリップボードが空です');
        return;
      }
      await store.importCcfoliaCharacter(text);
      showToast('ccfolia 駒を取り込みました');
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      showToast(`駒の貼り付けに失敗しました: ${msg}`);
    }
  }

  async function handleUpdateFieldItem(
    kind: 'panel' | 'piece',
    id: string,
    patch: Partial<FieldPanelItem & FieldPieceItem>,
    immediate?: boolean,
  ) {
    if (!store.activeSceneId) return;
    await store.updatePanelOrPiece(store.activeSceneId, kind, id, patch, immediate);
  }

  async function handleDeleteFieldItem(kind: 'panel' | 'piece', id: string) {
    if (!store.activeSceneId) return;
    await store.deletePanelOrPiece(store.activeSceneId, kind, id);
  }

  async function handleUpdateCharacterStatus(char: CharacterView, key: string, nextVal: number) {
    await store.updateCharacterStatus(char.manifestId, {
      statuses: [{ label: key, value: nextVal }],
    });
  }

  async function handleCreateTab(payload: CreateTabPayload) {
    const targetSceneId = payload.scope === 'global' ? null : store.activeSceneId;
    const addr = await store.createTab(targetSceneId, payload.name, {
      secret: payload.secret,
      allowedUsers: payload.allowedUserIds,
    });
    await store.setActiveTab(addr);
  }

  async function handleSendMessage(payload: LogPanelSendPayload) {
    const targetAddr = payload.channelAddrHex || store.activeTabAddr;
    if (!targetAddr) return;
    await store.sendMessage(targetAddr, payload.content, {
      characterId: payload.characterId,
      speaker: payload.speakerOverride || payload.speaker,
      replyTo: payload.replyTo,
      attachments: payload.attachments,
    });
    pendingAttachments = [];
    replyToHead = undefined;
  }

  async function handleEditMessage(head: string, newContent: string) {
    if (!store.activeTabAddr) return;
    await store.editMessage(store.activeTabAddr, head, newContent);
  }

  async function handleDeleteMessage(head: string) {
    if (!store.activeTabAddr) return;
    await store.deleteMessage(store.activeTabAddr, head);
  }

  async function handleExport(scope: 'scene' | 'room', format: 'html' | 'toml') {
    try {
      const out = await store.exportLog({ scope, format });
      const blob = new Blob([out.content], { type: out.mimeType });
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = out.filename;
      a.click();
      URL.revokeObjectURL(url);
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err));
    }
  }

  async function handleConfirmSplit(payload: SceneSplitConfirmPayload) {
    const createdIds = await store.splitScenes(
      payload.sourceSceneId,
      payload.newScenes.map((draft) => ({
        name: draft.name.trim(),
        isSecret: draft.isSecret,
        templateSceneId: draft.templateSceneId,
        userIds: draft.userIds,
      })),
      { remainingUsersByExistingScene: payload.remainingUsersByExistingScene },
    );
    sceneSplitOpen = false;
    if (createdIds[0]) {
      await store.setActiveScene(createdIds[0]);
    }
  }

  async function handleSelectBackground(bgi: BackgroundImage | null) {
    if (!store.activeSceneId) return;
    await store.setBgi(store.activeSceneId, bgi);
  }

  async function handleStopBgm() {
    if (!store.activeSceneId) return;
    await store.setBgm(store.activeSceneId, []);
  }

  async function handleSignOut() {
    try {
      await api.logout();
      onNavigateHome?.();
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err));
    }
  }

  async function handlePlacePiece(characterId: string) {
    if (!store.activeSceneId) return;
    const ch = store.characters.find((c) => c.manifestId === characterId);
    const picUrl = resolveCharacterPictureUrl(ch, undefined, api);
    const size = await measureImageFitSize(
      picUrl,
      DEFAULT_PIECE_LONG_EDGE,
      { x: DEFAULT_PIECE_LONG_EDGE, y: DEFAULT_PIECE_LONG_EDGE },
    );
    await store.placeCharacterPiece(
      store.activeSceneId,
      characterId,
      {
        x: Math.round(-panX + 160),
        y: Math.round(-panY + 160),
        z: 2,
      },
      size,
    );
  }

  async function confirmDeleteCharacter() {
    if (!deletingCharacter) return;
    const target = deletingCharacter;
    deleteCharDialogOpen = false;
    deletingCharacter = null;
    try {
      await store.deleteCharacter(target.manifestId);
      if (selectedCharacterId === target.manifestId) {
        selectedCharacterId = null;
      }
      showToast(`${target.name} を削除しました`);
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err));
    }
  }
</script>

<div class="room-shell" class:portrait={isPortrait}>
  {#if store.loading}
    <div class="loading-bar">
      <LinearProgress indeterminate />
    </div>
  {/if}

  {#if activeBgmUrl}
    <audio bind:this={audioEl} src={activeBgmUrl} autoplay loop class="sr-only-audio"></audio>
  {/if}

  <main class="field-stage">
    <FieldPanel
      {store}
      {api}
      {isPortrait}
      bind:scale
      bind:panX
      bind:panY
      onUpdateItem={handleUpdateFieldItem}
      onDeleteItem={handleDeleteFieldItem}
    />

    <NovelLayer
      {store}
      {api}
      zIndex={10}
      onHeightChange={(h) => {
        novelFrameHeight = h;
      }}
    />

    <div class="island-layer">
      <div class="island-top-left">
        <div class="room-menu-pill" aria-label="ルームメニュー">
          <Button
            bind:element={roomMenuAnchorEl}
            variant="text"
            size="s"
            shape="round"
            onpointerdown={handleRoomPillPointerDown}
            onclick={handleRoomPillClick}
          >
            <span class="room-menu-pill-label">{roomPillLabel}</span>
            {#snippet end()}
              <Icon>expand_more</Icon>
            {/snippet}
          </Button>
        </div>

        <CharacterIsland
          {store}
          {api}
          {isPortrait}
          onUpdateStatus={handleUpdateCharacterStatus}
          onEditCharacter={(char) => {
            editingCharacter = char;
            characterModalOpen = true;
          }}
          onCreateCharacter={() => {
            editingCharacter = null;
            characterModalOpen = true;
          }}
          onPasteCharacter={handlePasteCharacter}
          onOpenRoster={() => {
            rosterDialogOpen = true;
          }}
        />
      </div>

      <div class="island-top-right">
        <SceneIsland
          {store}
          {api}
          {isPortrait}
          bind:bgmVolume
          bind:bgmMuted
          onOpenRoomSettings={() => {
            roomSettingsOpen = true;
          }}
          onOpenSceneSplit={() => {
            sceneSplitOpen = true;
          }}
          onOpenAssetPicker={(kind) => {
            openAssetPicker(kind === 'audio' ? 'bgm' : 'bgi', kind);
          }}
          onSelectBackground={handleSelectBackground}
          onStopBgm={handleStopBgm}
          onOpenAccountSettings={() => {
            accountSettingsOpen = true;
          }}
          onSignIn={() => onNavigateHome?.()}
          onSignOut={handleSignOut}
          onFeedback={showToast}
        />
      </div>

      <div
        class="island-bottom-right"
        style="--novel-offset: {novelFrameHeight}px;"
      >
        <TabletopIsland
          bind:logOpen
          canWrite={store.canUseAssets && store.canWriteTabletop}
          {isPortrait}
          onZoomIn={() => {
            scale = Math.min(4, +(scale * 1.2).toFixed(3));
          }}
          onZoomOut={() => {
            scale = Math.max(0.25, +(scale / 1.2).toFixed(3));
          }}
          onToggleLog={() => {
            logOpen = !logOpen;
          }}
          onAddPanel={() => openAssetPicker('panel', 'image')}
        />
      </div>
    </div>
  </main>

  <LogPanel
    bind:open={logOpen}
    {isPortrait}
    loading={store.sceneLoading}
    sceneName={store.activeScene?.name ?? store.roomName}
    canRenameScene={Boolean(
      store.activeScene &&
        store.activeScene.manifestId !== ROOT_MANIFEST_ID &&
        store.canWriteTabletop,
    )}
    localTabs={store.activeScene?.localTabs ?? []}
    globalTabs={store.globalTabs}
    activeTabAddr={store.activeTabAddr}
    messages={store.activeTabMessages}
    characters={store.characters}
    bind:selectedCharacterId
    userProfiles={store.userProfiles}
    {roomUsers}
    currentUserId={store.currentUserId}
    isChannelOwner={store.isRoomOwner}
    canCreateLocalTab={store.canCreateLocalTab}
    canCreateGlobalTab={store.canCreateGlobalTab}
    canUseAssets={store.canUseAssets}
    canSplitScene={store.canSplitScene}
    downloadUrl={(tin) => api.downloadUrl(tin)}
    bind:replyToHead
    bind:pendingAttachments
    {attachmentNames}
    onClose={() => {
      logOpen = false;
    }}
    onOpenMetro={(anchorEl) => {
      logMetroAnchorEl = anchorEl;
      logMetroOpen = !logMetroOpen;
    }}
    onSelectTab={(addr) => void store.setActiveTab(addr)}
    onCreateTab={handleCreateTab}
    onExport={handleExport}
    onSendMessage={handleSendMessage}
    onEditMessage={handleEditMessage}
    onDeleteMessage={handleDeleteMessage}
    onAttachFile={() => openAssetPicker('attachment', 'all')}
    onOpenSceneSplit={() => {
      sceneSplitOpen = true;
    }}
    onRenameScene={async (nextName) => {
      if (!store.activeSceneId) return;
      await store.renameScene(store.activeSceneId, nextName);
    }}
  />

  <AdaptiveMenu
    bind:open={roomMenuOpen}
    anchor={roomMenuAnchorEl}
    portrait={isPortrait}
    headline={roomPillLabel}
    placement="bottom-start"
    options={{ offset: 6, estimatedWidth: 200, estimatedHeight: 120 }}
  >
    {#if store.isRoomOwner}
      <MenuItem
        onclick={() => {
          roomMenuOpen = false;
          roomSettingsOpen = true;
        }}
      >
        {#snippet start()}
          <Icon>tune</Icon>
        {/snippet}
        部屋設定
      </MenuItem>
      <Divider />
    {/if}
    <MenuItem
      onclick={() => {
        roomMenuOpen = false;
        if (onNavigateHome) {
          onNavigateHome();
        } else if (typeof window !== 'undefined') {
          window.location.assign('/');
        }
      }}
    >
      {#snippet start()}
        <Icon>home</Icon>
      {/snippet}
      ホームに戻る
    </MenuItem>
  </AdaptiveMenu>

  <RoomSettingsModal
    bind:open={roomSettingsOpen}
    {store}
    {api}
    onClose={() => {
      roomSettingsOpen = false;
    }}
  />

  {#if store.currentUser}
    <AccountSettingsDialog
      bind:open={accountSettingsOpen}
      {api}
      user={store.currentUser}
      onUpdated={async () => {
        await store.initialize();
        showToast('アカウント設定を保存しました');
      }}
    />
  {/if}

  <SceneSplitModal
    bind:open={sceneSplitOpen}
    {store}
    scenes={store.scenes}
    sourceSceneId={store.activeSceneId}
    onConfirmSplit={handleConfirmSplit}
    onCancel={() => {
      sceneSplitOpen = false;
    }}
  />

  <CharacterEditModal
    bind:open={characterModalOpen}
    {store}
    {api}
    character={editingCharacter}
    onSave={() => {
      characterModalOpen = false;
      editingCharacter = null;
    }}
    onCancel={() => {
      characterModalOpen = false;
      editingCharacter = null;
    }}
  />

  <AssetPickerModal
    bind:open={assetPickerOpen}
    {api}
    filterKind={assetPickerKind}
    onSelect={handleAssetSelected}
    onClose={() => {
      assetPickerOpen = false;
      assetPickerTarget = null;
      void refreshAttachmentNames();
    }}
  />

  <SceneMetroPopover
    bind:open={logMetroOpen}
    anchor={logMetroAnchorEl}
    {isPortrait}
    placement="bottom-end"
    {store}
    onOpenSceneSplit={() => {
      sceneSplitOpen = true;
    }}
  />

  <Dialog bind:open={rosterDialogOpen} headline="全キャラクター一覧">
    <div class="piece-picker-body">
      {#if store.characters.length === 0}
        <p class="empty-hint">まだキャラクターが登録されていません。</p>
      {:else}
        <List>
          {#each store.characters as char (char.manifestId)}
            {@const isPlaced = placedCharIdSet.has(char.manifestId)}
            {@const iconUrl = resolveCharacterIconUrl(char, api)}
            <ListItem
              supportingText={isPlaced ? '現在の盤面に駒を配置済み' : '現在の盤面には未配置'}
            >
              {#snippet avatar()}
                {#if iconUrl}
                  <img class="roster-avatar-img" src={iconUrl} alt={char.name} />
                {:else}
                  {resolveInitial(char.name)}
                {/if}
              {/snippet}
              {char.name}
              {#snippet end()}
                <div class="roster-item-actions">
                  {#if store.canWriteTabletop}
                    <IconButton
                      variant="text"
                      size="s"
                      aria-label="盤面に駒を配置"
                      onclick={() => {
                        void handlePlacePiece(char.manifestId);
                        rosterDialogOpen = false;
                      }}
                    >
                      <Icon>add_location_alt</Icon>
                    </IconButton>
                  {/if}
                  {#if store.canEditCharacter(char)}
                    <IconButton
                      variant="text"
                      size="s"
                      aria-label="キャラクターを編集"
                      onclick={() => {
                        rosterDialogOpen = false;
                        editingCharacter = char;
                        characterModalOpen = true;
                      }}
                    >
                      <Icon>edit</Icon>
                    </IconButton>
                  {/if}
                  {#if store.canDeleteCharacter(char)}
                    <IconButton
                      variant="text"
                      size="s"
                      class="roster-delete-btn"
                      aria-label="キャラクターを削除"
                      onclick={() => {
                        deletingCharacter = char;
                        deleteCharDialogOpen = true;
                      }}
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
      {#if store.canWriteRoom}
        <Button
          variant="tonal"
          onclick={() => {
            rosterDialogOpen = false;
            editingCharacter = null;
            characterModalOpen = true;
          }}
        >
          {#snippet start()}<Icon>add</Icon>{/snippet}
          新規作成
        </Button>
      {/if}
      <Button
        variant="outlined"
        onclick={() => {
          rosterDialogOpen = false;
        }}
      >
        閉じる
      </Button>
    {/snippet}
  </Dialog>

  <Dialog bind:open={deleteCharDialogOpen} headline="キャラクターを削除">
    <p class="empty-hint">
      「{deletingCharacter?.name ?? ''}」を削除しますか？（manifest をトゥームストーンに置き換え、盤面上の駒も取り除きます）
    </p>
    {#snippet actions()}
      <Button
        variant="outlined"
        onclick={() => {
          deleteCharDialogOpen = false;
          deletingCharacter = null;
        }}
      >
        キャンセル
      </Button>
      <Button
        variant="filled"
        class="destructive-confirm-btn"
        onclick={() => void confirmDeleteCharacter()}
      >
        削除する
      </Button>
    {/snippet}
  </Dialog>

  {#if toastMessage}
    <Snackbar open={true}>{toastMessage}</Snackbar>
  {/if}
</div>

<style>
  .room-shell {
    position: relative;
    display: flex;
    width: 100%;
    height: var(--alht-vv-height, 100dvh);
    overflow: hidden;
    background: var(--np-color-background);
    color: var(--np-color-on-background);
  }

  .loading-bar {
    position: fixed;
    top: 0;
    left: 0;
    right: 0;
    z-index: 100;
  }

  .sr-only-audio {
    display: none;
  }

  .field-stage {
    position: relative;
    flex: 1 1 auto;
    min-width: 0;
    height: 100%;
    overflow: hidden;
  }

  .island-layer {
    position: absolute;
    inset: 0;
    pointer-events: none;
    z-index: 20;
  }

  .island-top-left {
    position: absolute;
    top: 16px;
    left: 16px;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 0.75rem;
    pointer-events: none;
  }

  .island-top-left > :global(*) {
    pointer-events: auto;
  }

  .room-menu-pill {
    display: inline-flex;
    align-items: center;
    background-color: var(--np-color-surface-container-high);
    color: var(--np-color-on-surface);
    border-radius: var(--np-shape-corner-full);
    box-shadow: var(--np-elevation-2);
    min-height: 2.75rem;
    max-width: min(16rem, calc(100vw - 14rem));
    overflow: hidden;
  }

  .room-menu-pill-label {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 11.5rem;
    display: inline-block;
  }

  .island-top-right {
    position: absolute;
    top: 16px;
    right: 16px;
    max-width: calc(100% - 32px);
    pointer-events: auto;
  }

  .island-bottom-right {
    position: absolute;
    bottom: calc(16px + var(--novel-offset, 0px));
    right: 16px;
    pointer-events: auto;
    transition: bottom var(--np-motion-expressive-fast-spatial, 200ms cubic-bezier(0.2, 0, 0, 1));
  }

  .piece-picker-body {
    min-width: 280px;
    max-height: 55vh;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  .roster-item-actions {
    display: flex;
    align-items: center;
    gap: 0.25rem;
  }

  .roster-avatar-img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  :global(.roster-delete-btn) {
    --np-icon-button-icon-color: var(--np-color-error);
    color: var(--np-color-error);
  }

  :global(.destructive-confirm-btn) {
    --np-button-container-color: var(--np-color-error);
    --np-button-label-text-color: var(--np-color-on-error);
  }

  .empty-hint {
    margin: 0;
    color: var(--np-color-on-surface-variant);
  }
</style>
