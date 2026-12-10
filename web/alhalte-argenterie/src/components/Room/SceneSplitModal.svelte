<script lang="ts" module>
  export interface SplitNewSceneDraft {
    id: string;
    name: string;
    templateSceneId: string | null;
    isSecret: boolean;
    userIds: string[];
  }

  export interface SceneSplitConfirmPayload {
    sourceSceneId: string;
    newScenes: SplitNewSceneDraft[];
    remainingUsersByExistingScene: Record<string, string[]>;
  }
</script>

<script lang="ts">
  import { onMount } from 'svelte';
  import {
    Button,
    Card,
    Dialog,
    Divider,
    IconButton,
    InputChip,
    List,
    ListItem,
    Menu,
    MenuItem,
    Sheet,
    Switch,
  } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import { formatManifestId, type RoomStore } from '../../lib/roomStore.svelte';
  import type { SceneView, UserProfile } from '../../lib/types';
  import {
    applyMenuPosition,
    bindManualPopoverDismiss,
    getMenuPositionStyle,
    type MenuPositionOptions,
  } from '../../utils/menuPosition';

  interface Props {
    open?: boolean;
    store?: RoomStore;
    scenes?: SceneView[];
    users?: UserProfile[];
    sourceSceneId?: string;
    onConfirmSplit?: (payload: SceneSplitConfirmPayload) => void | Promise<void>;
    onCancel?: () => void;
  }

  interface NewSceneState {
    id: string;
    name: string;
    templateSceneId: string | null;
    isSecret: boolean;
  }

  let {
    open = $bindable(false),
    store,
    scenes: propScenes,
    users: propUsers,
    sourceSceneId: propSourceSceneId,
    onConfirmSplit,
    onCancel,
  }: Props = $props();

  const resolvedScenes = $derived(propScenes ?? store?.scenes ?? []);

  // DAG head scenes only: scenes whose manifestId does not appear in any other scene's parents
  const headScenes = $derived.by(() => {
    const parentIdSet = new Set<string>();
    for (const scene of resolvedScenes) {
      const selfId = formatManifestId(scene.manifestId);
      for (const pid of scene.parents) {
        const norm = formatManifestId(pid);
        if (norm !== selfId) {
          parentIdSet.add(norm);
        }
      }
    }
    const heads = resolvedScenes.filter(
      (s) => !parentIdSet.has(formatManifestId(s.manifestId)),
    );
    return heads.length > 0 ? heads : resolvedScenes;
  });

  const resolvedUsers = $derived.by<UserProfile[]>(() => {
    if (propUsers && propUsers.length > 0) {
      return propUsers;
    }
    if (!store) return [];
    const idSet = new Set<string>();
    for (const uid of store.roomMemberUserIds ?? []) {
      if (uid) idSet.add(uid);
    }
    for (const uid of Object.keys(store.userProfiles ?? {})) {
      if (uid) idSet.add(uid);
    }
    if (store.currentUserId) {
      idSet.add(store.currentUserId);
    }
    for (const scene of headScenes) {
      for (const uid of scene.userIds ?? []) {
        if (uid) idSet.add(uid);
      }
    }
    return [...idSet].map(
      (uid) =>
        store.userProfiles[uid] ?? {
          user_id: uid,
          username: uid.slice(0, 8),
          dispname: uid.slice(0, 8),
        },
    );
  });

  const resolvedSourceSceneId = $derived(
    propSourceSceneId ??
      store?.activeSceneId ??
      headScenes[0]?.manifestId ??
      resolvedScenes[0]?.manifestId ??
      '00000000',
  );

  // State initialized per modal open
  let originSceneByUser = $state<Record<string, string>>({});
  let currentSceneByUser = $state<Record<string, string>>({});
  let newScenes = $state<NewSceneState[]>([]);
  let selectedUserIds = $state<string[]>([]);
  let draggingUserIds = $state<string[]>([]);
  let shakingSceneId = $state<string | null>(null);
  let shakeTimer: ReturnType<typeof setTimeout> | null = null;
  let errorMessage = $state<string | null>(null);
  let busy = $state(false);
  let nextNewSceneSeq = 1;

  // Options Menu / Bottom Sheet state
  let isPortrait = $state(false);
  let activeOptionsSceneId = $state<string | null>(null);
  let optionsAnchor = $state<HTMLElement | undefined>(undefined);
  let optionsMenuEl = $state<HTMLDivElement | undefined>(undefined);
  let optionsMenuOpen = $state(false);
  let optionsMenuStyle = $state('');
  let optionsSheetOpen = $state(false);
  let longPressTimer: ReturnType<typeof setTimeout> | null = null;

  const optionsMenuOptions: MenuPositionOptions = {
    placement: 'bottom-end',
    offset: 4,
    estimatedWidth: 240,
    estimatedHeight: 240,
  };

  onMount(() => {
    if (typeof window === 'undefined') return;
    const mq = window.matchMedia('(orientation: portrait)');
    const sync = () => {
      isPortrait = mq.matches || window.innerHeight > window.innerWidth;
    };
    sync();
    mq.addEventListener('change', sync);
    window.addEventListener('resize', sync);
    return () => {
      mq.removeEventListener('change', sync);
      window.removeEventListener('resize', sync);
    };
  });

  $effect(() => {
    if (!isPortrait && optionsMenuOpen && optionsMenuEl) {
      return bindManualPopoverDismiss(optionsMenuEl, () => {
        optionsMenuOpen = false;
      });
    }
  });

  function resolveUserIconUrl(tinOrUrl: string | undefined): string {
    if (!tinOrUrl) return '';
    if (
      tinOrUrl.startsWith('http://') ||
      tinOrUrl.startsWith('https://') ||
      tinOrUrl.startsWith('/') ||
      tinOrUrl.startsWith('data:') ||
      tinOrUrl.startsWith('blob:')
    ) {
      return tinOrUrl;
    }
    return `/cellar/${encodeURIComponent(tinOrUrl)}/download`;
  }

  function formatUserChipLabel(user: UserProfile): string {
    const disp = user.dispname?.trim();
    const uname = user.username?.trim();
    if (disp && uname && disp !== uname) {
      return `${disp} (@${uname})`;
    }
    if (disp) return disp;
    if (uname) return `@${uname}`;
    return user.user_id.slice(0, 8);
  }

  function userInitial(user: UserProfile): string {
    return (user.dispname || user.username || user.user_id).slice(0, 1).toUpperCase();
  }

  function resetDraft(): void {
    const origins: Record<string, string> = {};
    const currents: Record<string, string> = {};
    const normSourceId = formatManifestId(resolvedSourceSceneId);
    const fallbackScene =
      headScenes.find((s) => formatManifestId(s.manifestId) === normSourceId) ??
      headScenes[0] ??
      resolvedScenes[0];
    const fallbackSceneId = fallbackScene?.manifestId ?? resolvedSourceSceneId;

    for (const user of resolvedUsers) {
      const uid = user.user_id;
      const ownerScene =
        headScenes.find(
          (s) =>
            s.manifestId === fallbackSceneId &&
            (s.userIds ?? []).includes(uid),
        ) ??
        headScenes.find((s) => (s.userIds ?? []).includes(uid)) ??
        fallbackScene;

      const originId = ownerScene?.manifestId ?? fallbackSceneId;
      origins[uid] = originId;
      currents[uid] = originId;
    }

    originSceneByUser = origins;
    currentSceneByUser = currents;
    newScenes = [];
    selectedUserIds = [];
    draggingUserIds = [];
    shakingSceneId = null;
    errorMessage = null;
    nextNewSceneSeq = 1;
  }

  let wasOpen = false;
  $effect(() => {
    if (open && !wasOpen) {
      resetDraft();
    }
    wasOpen = open;
  });

  $effect(() => {
    if (!isPortrait && optionsMenuOpen && optionsAnchor) {
      optionsMenuStyle = getMenuPositionStyle(optionsAnchor, optionsMenuOptions);
    }
  });

  $effect(() => {
    if (!isPortrait && optionsMenuOpen && optionsMenuEl && optionsAnchor) {
      let cleanup = applyMenuPosition(optionsMenuEl, optionsAnchor, optionsMenuOptions);
      const raf = requestAnimationFrame(() => {
        if (optionsMenuOpen && optionsMenuEl && optionsAnchor) {
          cleanup();
          cleanup = applyMenuPosition(optionsMenuEl, optionsAnchor, optionsMenuOptions);
        }
      });
      return () => {
        cancelAnimationFrame(raf);
        cleanup();
      };
    }
  });

  const existingHeadSceneIds = $derived(new Set(headScenes.map((s) => s.manifestId)));
  const newSceneIds = $derived(new Set(newScenes.map((s) => s.id)));

  // Chunk newScenes into rows where each row has max 3 columns, leaving room for `+` pill
  const newSceneRows = $derived.by(() => {
    const rows: Array<{ scenes: NewSceneState[]; showAddPill: boolean }> = [];
    for (let i = 0; i < newScenes.length; i += 3) {
      const slice = newScenes.slice(i, i + 3);
      const isLast = i + 3 >= newScenes.length;
      rows.push({
        scenes: slice,
        showAddPill: isLast && slice.length < 3,
      });
    }
    if (newScenes.length === 0 || newScenes.length % 3 === 0) {
      rows.push({ scenes: [], showAddPill: true });
    }
    return rows;
  });

  function usersInScene(sceneId: string): UserProfile[] {
    return resolvedUsers.filter((u) => currentSceneByUser[u.user_id] === sceneId);
  }

  function triggerShake(targetSceneId: string): void {
    shakingSceneId = null;
    if (shakeTimer) clearTimeout(shakeTimer);
    // Re-trigger CSS animation on next microtask/frame
    queueMicrotask(() => {
      shakingSceneId = targetSceneId;
      shakeTimer = setTimeout(() => {
        if (shakingSceneId === targetSceneId) {
          shakingSceneId = null;
        }
      }, 480);
    });
  }

  function moveUsersToScene(userIds: string[], targetSceneId: string): void {
    if (userIds.length === 0) return;

    const isTargetNew = newSceneIds.has(targetSceneId);
    const isTargetExisting = existingHeadSceneIds.has(targetSceneId);
    if (!isTargetNew && !isTargetExisting) return;

    let rejected = false;
    const nextMap = { ...currentSceneByUser };

    for (const uid of userIds) {
      const originId = originSceneByUser[uid];
      if (isTargetNew || (isTargetExisting && targetSceneId === originId)) {
        nextMap[uid] = targetSceneId;
      } else {
        rejected = true;
      }
    }

    currentSceneByUser = nextMap;
    if (rejected) {
      triggerShake(targetSceneId);
    } else {
      selectedUserIds = [];
    }
  }

  function toggleUserSelection(userId: string, event: MouseEvent): void {
    event.stopPropagation();
    if (selectedUserIds.includes(userId)) {
      selectedUserIds = selectedUserIds.filter((id) => id !== userId);
    } else {
      selectedUserIds = [...selectedUserIds, userId];
    }
  }

  function handleScenePanelClick(targetSceneId: string): void {
    if (selectedUserIds.length > 0) {
      moveUsersToScene(selectedUserIds, targetSceneId);
    }
  }

  function handleUserDragStart(userId: string, event: DragEvent): void {
    const batch =
      selectedUserIds.includes(userId) && selectedUserIds.length > 0
        ? [...selectedUserIds]
        : [userId];
    draggingUserIds = batch;
    if (event.dataTransfer) {
      event.dataTransfer.effectAllowed = 'move';
      event.dataTransfer.setData('text/plain', JSON.stringify(batch));
    }
  }

  function handleSceneDrop(targetSceneId: string, event: DragEvent): void {
    event.preventDefault();
    let ids = [...draggingUserIds];
    if (ids.length === 0 && event.dataTransfer) {
      try {
        const raw = event.dataTransfer.getData('text/plain');
        const parsed = JSON.parse(raw) as unknown;
        if (Array.isArray(parsed)) {
          ids = parsed.map(String);
        }
      } catch {
        // Ignore invalid drag data
      }
    }
    draggingUserIds = [];
    moveUsersToScene(ids, targetSceneId);
  }

  function addNewScene(): void {
    const seq = nextNewSceneSeq++;
    const id = `new_scene_${seq}_${Date.now().toString(36)}`;
    newScenes = [
      ...newScenes,
      {
        id,
        name: '',
        templateSceneId: resolvedSourceSceneId || null,
        isSecret: false,
      },
    ];
  }

  function deleteNewScene(sceneId: string): void {
    optionsMenuOpen = false;
    optionsSheetOpen = false;
    const nextMap = { ...currentSceneByUser };
    for (const [uid, assigned] of Object.entries(nextMap)) {
      if (assigned === sceneId) {
        nextMap[uid] = originSceneByUser[uid] ?? resolvedSourceSceneId;
      }
    }
    currentSceneByUser = nextMap;
    newScenes = newScenes.filter((s) => s.id !== sceneId);
    if (activeOptionsSceneId === sceneId) {
      activeOptionsSceneId = null;
    }
  }

  function updateNewScene(sceneId: string, patch: Partial<NewSceneState>): void {
    newScenes = newScenes.map((s) => (s.id === sceneId ? { ...s, ...patch } : s));
  }

  function openSceneOptions(sceneId: string, anchorEl: HTMLElement): void {
    activeOptionsSceneId = sceneId;
    optionsAnchor = anchorEl;
    if (isPortrait) {
      optionsMenuOpen = false;
      optionsSheetOpen = true;
    } else {
      optionsSheetOpen = false;
      optionsMenuStyle = getMenuPositionStyle(anchorEl, optionsMenuOptions);
      optionsMenuOpen = true;
    }
  }

  function handleScenePointerDown(sceneId: string, event: PointerEvent): void {
    if (event.button !== 0) return;
    const target = event.currentTarget as HTMLElement;
    if (longPressTimer) clearTimeout(longPressTimer);
    longPressTimer = setTimeout(() => {
      openSceneOptions(sceneId, target);
    }, 520);
  }

  function cancelLongPress(): void {
    if (longPressTimer) {
      clearTimeout(longPressTimer);
      longPressTimer = null;
    }
  }

  function handleSceneContextMenu(sceneId: string, event: MouseEvent): void {
    event.preventDefault();
    openSceneOptions(sceneId, event.currentTarget as HTMLElement);
  }

  const activeOptionsScene = $derived(
    newScenes.find((s) => s.id === activeOptionsSceneId) ?? null,
  );

  async function handleConfirm(): Promise<void> {
    if (newScenes.length === 0) return;
    busy = true;
    errorMessage = null;
    try {
      const remainingByExisting: Record<string, string[]> = {};
      for (const s of headScenes) {
        remainingByExisting[s.manifestId] = usersInScene(s.manifestId).map((u) => u.user_id);
      }
      const draftOutputs: SplitNewSceneDraft[] = newScenes.map((ns) => ({
        id: ns.id,
        name: '',
        templateSceneId: ns.templateSceneId,
        isSecret: ns.isSecret,
        userIds: usersInScene(ns.id).map((u) => u.user_id),
      }));

      const payload: SceneSplitConfirmPayload = {
        sourceSceneId: resolvedSourceSceneId,
        newScenes: draftOutputs,
        remainingUsersByExistingScene: remainingByExisting,
      };

      if (onConfirmSplit) {
        await onConfirmSplit(payload);
      } else if (store) {
        for (const ns of draftOutputs) {
          await store.createScene(ns.name, {
            parents: [resolvedSourceSceneId],
            userIds: ns.userIds,
            copyTabletopFrom: ns.templateSceneId ?? undefined,
          });
        }
      }
      open = false;
    } catch (err) {
      errorMessage = err instanceof Error ? err.message : 'シーンの振り分けに失敗しました';
    } finally {
      busy = false;
    }
  }

  function handleCancel(): void {
    open = false;
    onCancel?.();
  }
</script>

{#snippet userChipList(sceneUsers: UserProfile[], emptyText: string)}
  <div class="scene-user-list" role="list">
    {#if sceneUsers.length === 0}
      <span class="empty-user-hint">{emptyText}</span>
    {:else}
      {#each sceneUsers as user (user.user_id)}
        {@const iconUrl = resolveUserIconUrl(user.icon)}
        <div
          class="draggable-user-wrap"
          role="listitem"
          draggable="true"
          ondragstart={(e) => handleUserDragStart(user.user_id, e)}
        >
          <InputChip
            label={formatUserChipLabel(user)}
            selected={selectedUserIds.includes(user.user_id)}
            onclick={(e) => toggleUserSelection(user.user_id, e)}
          >
            {#snippet avatar()}
              {#if iconUrl}
                <img
                  src={iconUrl}
                  alt={user.dispname || user.username}
                  class="chip-avatar-img"
                />
              {:else}
                <span class="chip-avatar-initial" aria-hidden="true">
                  {userInitial(user)}
                </span>
              {/if}
            {/snippet}
          </InputChip>
        </div>
      {/each}
    {/if}
  </div>
{/snippet}

<Dialog
  bind:open
  headline="シーンの振り分け"
  supportingText="ユーザーをドラッグまたは選択して移動し、新しいシーンへ分割します。"
  divider
  class="scene-split-dialog"
  onclose={() => onCancel?.()}
>
  <div class="split-layout">
    {#if errorMessage}
      <div class="error-banner" role="alert">
        <Icon>error</Icon>
        <span>{errorMessage}</span>
      </div>
    {/if}

    <!-- Top Panel: DAG Head Scenes -->
    <section class="split-section-panel" aria-label="既存のシーン">
      <div class="panel-header">
        <span class="panel-title">既存のシーン</span>
        {#if selectedUserIds.length > 0}
          <span class="selection-badge">{selectedUserIds.length} 人選択中（移動先をクリック）</span>
        {/if}
      </div>

      <div class="existing-scenes-grid">
        {#each headScenes as scene (scene.manifestId)}
          {@const sceneUsers = usersInScene(scene.manifestId)}
          <!-- svelte-ignore a11y_click_events_have_key_events -->
          <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
          <div
            class={[
              'scene-drop-card',
              'existing-scene-card',
              shakingSceneId === scene.manifestId && 'scene-shake',
              selectedUserIds.length > 0 && 'scene-clickable-target',
            ]}
            role="region"
            aria-label={scene.name || `Scene ${scene.manifestId}`}
            data-scene-id={scene.manifestId}
            onclick={() => handleScenePanelClick(scene.manifestId)}
            ondragover={(e) => e.preventDefault()}
            ondrop={(e) => handleSceneDrop(scene.manifestId, e)}
          >
            <div class="scene-card-head">
              <span class="scene-card-name">{scene.name.trim() || `Scene ${scene.manifestId}`}</span>
              <span class="scene-count-pill">{sceneUsers.length}</span>
            </div>

            {@render userChipList(sceneUsers, 'ユーザーなし')}
          </div>
        {/each}
      </div>
    </section>

    <!-- Bottom Panel: New Split Scenes (nameless) + `+` Pill -->
    <section class="split-section-panel split-bottom-panel" aria-label="新規シーン">
      <div class="panel-header">
        <span class="panel-title">分岐先の新規シーン</span>
        <span class="panel-hint">長押し / 右クリック / ⋮ で詳細設定</span>
      </div>

      <p class="split-helper-caption">振り分けたユーザーの駒は新シーンへ自動でコピーされます</p>

      <div class="new-scenes-rows">
        {#each newSceneRows as row, rowIdx (rowIdx)}
          <div class="new-scene-flex-row">
            {#each row.scenes as ns (ns.id)}
              {@const nsUsers = usersInScene(ns.id)}
              <!-- svelte-ignore a11y_click_events_have_key_events -->
              <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
              <div
                class={[
                  'scene-drop-card',
                  'new-scene-card',
                  selectedUserIds.length > 0 && 'scene-clickable-target',
                ]}
                role="region"
                aria-label="新規分岐シーン"
                data-new-scene-id={ns.id}
                onclick={() => handleScenePanelClick(ns.id)}
                ondragover={(e) => e.preventDefault()}
                ondrop={(e) => handleSceneDrop(ns.id, e)}
                onpointerdown={(e) => handleScenePointerDown(ns.id, e)}
                onpointerup={cancelLongPress}
                onpointercancel={cancelLongPress}
                oncontextmenu={(e) => handleSceneContextMenu(ns.id, e)}
              >
                <div class="new-scene-head">
                  <div class="new-scene-badges">
                    {#if ns.isSecret}
                      <span class="meta-badge secret-badge">
                        <Icon>lock</Icon>
                        秘匿シーン
                      </span>
                    {/if}
                    {#if ns.templateSceneId}
                      {@const tpl = resolvedScenes.find(
                        (s) => s.manifestId === ns.templateSceneId,
                      )}
                      {#if tpl}
                        <span class="meta-badge">
                          テンプレート: {tpl.name.trim() || `Scene ${tpl.manifestId}`}
                        </span>
                      {/if}
                    {/if}
                  </div>
                  <div class="new-scene-menu-trigger">
                    <IconButton
                      type="button"
                      variant="text"
                      size="s"
                      aria-label="シーン設定"
                      onclick={(e) => {
                        e.stopPropagation();
                        openSceneOptions(ns.id, e.currentTarget as HTMLElement);
                      }}
                    >
                      <Icon>more_vert</Icon>
                    </IconButton>
                  </div>
                </div>

                {@render userChipList(nsUsers, 'ここにドロップまたはタップ')}
              </div>
            {/each}

            {#if row.showAddPill}
              <Card
                variant="filled"
                class="add-scene-pill-card"
                aria-label="新規シーンを追加"
                onclick={addNewScene}
              >
                <div class="add-scene-pill-inner">
                  <Icon>add</Icon>
                  <span>追加</span>
                </div>
              </Card>
            {/if}
          </div>
        {/each}
      </div>
    </section>
  </div>

  {#snippet actions()}
    <Button type="button" variant="outlined" disabled={busy} onclick={handleCancel}>
      キャンセル
    </Button>
    <Button
      type="button"
      variant="filled"
      disabled={busy || newScenes.length === 0}
      onclick={handleConfirm}
    >
      振り分け
    </Button>
  {/snippet}

  <!-- Landscape anchored Menu inside Dialog so modal showModal() does not mark it inert -->
  <Menu
    popover="manual"
    bind:open={optionsMenuOpen}
    bind:element={optionsMenuEl}
    anchor={optionsAnchor}
    style={optionsMenuStyle || undefined}
  >
    {#if activeOptionsScene}
      <MenuItem
        onclick={() => {
          if (activeOptionsScene) {
            updateNewScene(activeOptionsScene.id, { isSecret: !activeOptionsScene.isSecret });
          }
        }}
      >
        秘匿シーン
        {#snippet end()}
          <Switch
            selected={activeOptionsScene.isSecret}
            aria-label="秘匿シーン"
            onclick={(e) => e.stopPropagation()}
            onchange={(e) => {
              if (activeOptionsScene) {
                updateNewScene(activeOptionsScene.id, {
                  isSecret: (e.currentTarget as HTMLInputElement).checked,
                });
              }
            }}
          />
        {/snippet}
      </MenuItem>
      <Divider />
      <MenuItem
        selected={activeOptionsScene.templateSceneId === null}
        onclick={() => {
          if (activeOptionsScene) {
            updateNewScene(activeOptionsScene.id, { templateSceneId: null });
          }
        }}
      >
        テンプレート: なし（白紙）
      </MenuItem>
      {#each resolvedScenes as tplScene (tplScene.manifestId)}
        <MenuItem
          role="menuitemradio"
          selected={activeOptionsScene.templateSceneId === tplScene.manifestId}
          onclick={() => {
            if (activeOptionsScene) {
              updateNewScene(activeOptionsScene.id, {
                templateSceneId: tplScene.manifestId,
              });
            }
          }}
        >
          テンプレート: {tplScene.name.trim() || `Scene ${tplScene.manifestId}`}
        </MenuItem>
      {/each}
      <Divider />
      <MenuItem
        class="destructive-menu-item"
        onclick={() => activeOptionsScene && deleteNewScene(activeOptionsScene.id)}
      >
        {#snippet start()}<Icon>delete</Icon>{/snippet}
        削除
      </MenuItem>
    {/if}
  </Menu>
</Dialog>

<!-- Portrait Bottom Sheet for new scene options -->
<Sheet
  bind:open={optionsSheetOpen}
  placement="bottom"
  headline="シーン設定"
>
  {#if activeOptionsScene}
    <List>
      <ListItem>
        秘匿シーン
        {#snippet end()}
          <Switch
            selected={activeOptionsScene.isSecret}
            aria-label="秘匿シーン"
            onchange={(e) => {
              if (activeOptionsScene) {
                updateNewScene(activeOptionsScene.id, {
                  isSecret: (e.currentTarget as HTMLInputElement).checked,
                });
              }
            }}
          />
        {/snippet}
      </ListItem>
      <Divider />
      <ListItem
        selected={activeOptionsScene.templateSceneId === null}
        onclick={() => {
          if (activeOptionsScene) {
            updateNewScene(activeOptionsScene.id, { templateSceneId: null });
          }
        }}
      >
        テンプレート: なし（白紙）
      </ListItem>
      {#each resolvedScenes as tplScene (tplScene.manifestId)}
        <ListItem
          selected={activeOptionsScene.templateSceneId === tplScene.manifestId}
          onclick={() => {
            if (activeOptionsScene) {
              updateNewScene(activeOptionsScene.id, {
                templateSceneId: tplScene.manifestId,
              });
            }
          }}
        >
          テンプレート: {tplScene.name.trim() || `Scene ${tplScene.manifestId}`}
        </ListItem>
      {/each}
      <Divider />
      <ListItem
        class="destructive-menu-item"
        onclick={() => activeOptionsScene && deleteNewScene(activeOptionsScene.id)}
      >
        {#snippet start()}<Icon>delete</Icon>{/snippet}
        削除
      </ListItem>
    </List>
  {/if}
</Sheet>

<style>
  :global(.scene-split-dialog) {
    --np-dialog-container-width: 56rem;
  }

  .split-layout {
    display: flex;
    flex-direction: column;
    gap: 1rem;
    padding-block: 0.5rem;
  }

  .split-section-panel {
    border-radius: var(--np-shape-corner-large);
    background: var(--np-color-surface-container-low);
    border: 1px solid var(--np-color-outline-variant);
    padding: 0.875rem;
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
  }

  .panel-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem;
    flex-wrap: wrap;
  }

  .panel-title {
    font-size: 0.9375rem;
    font-weight: 600;
    color: var(--np-color-on-surface);
  }

  .panel-hint {
    font-size: 0.75rem;
    color: var(--np-color-on-surface-variant);
  }

  .split-helper-caption {
    margin: 0;
    font-size: 0.75rem;
    color: var(--np-color-on-surface-variant);
    line-height: 1.4;
  }

  .selection-badge {
    font-size: 0.75rem;
    font-weight: 600;
    padding: 0.125rem 0.625rem;
    border-radius: var(--np-shape-corner-full);
    background: var(--np-color-primary-container);
    color: var(--np-color-on-primary-container);
  }

  .existing-scenes-grid {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 0.75rem;
  }

  .new-scenes-rows {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
  }

  .new-scene-flex-row {
    display: flex;
    gap: 0.75rem;
    align-items: stretch;
  }

  .scene-drop-card {
    border-radius: var(--np-shape-corner-medium);
    background: var(--np-color-surface);
    border: 1px solid var(--np-color-outline-variant);
    padding: 0.75rem;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    min-height: 6.5rem;
    box-sizing: border-box;
    transition:
      border-color var(--np-motion-expressive-fast-effects, 150ms ease),
      background-color var(--np-motion-expressive-fast-effects, 150ms ease);
  }

  .new-scene-card {
    flex: 1 1 0;
    min-width: 0;
    position: relative;
  }

  .scene-clickable-target {
    cursor: pointer;
    border-color: var(--np-color-primary);
  }

  .scene-clickable-target:hover {
    background: var(--np-color-surface-container);
  }

  .scene-card-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem;
  }

  .scene-card-name {
    font-size: 0.875rem;
    font-weight: 600;
    color: var(--np-color-on-surface);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .scene-count-pill {
    font-size: 0.75rem;
    font-weight: 600;
    padding: 0.125rem 0.5rem;
    border-radius: var(--np-shape-corner-full);
    background: var(--np-color-secondary-container);
    color: var(--np-color-on-secondary-container);
  }

  .new-scene-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 0.25rem;
  }

  .new-scene-menu-trigger {
    flex: none;
    opacity: 0.78;
    transition: opacity var(--np-motion-expressive-fast-effects, 150ms ease);
  }

  .new-scene-card:hover .new-scene-menu-trigger,
  .new-scene-card:focus-within .new-scene-menu-trigger {
    opacity: 1;
  }

  .new-scene-badges {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    flex-wrap: wrap;
    gap: 0.25rem;
  }

  .meta-badge {
    display: inline-flex;
    align-items: center;
    gap: 0.25rem;
    font-size: 0.75rem;
    padding: 0.125rem 0.5rem;
    border-radius: var(--np-shape-corner-full);
    background: var(--np-color-surface-container-highest);
    color: var(--np-color-on-surface-variant);
  }

  .secret-badge {
    background: var(--np-color-tertiary-container);
    color: var(--np-color-on-tertiary-container);
  }

  .scene-user-list {
    display: flex;
    flex-wrap: wrap;
    gap: 0.375rem;
    align-items: flex-start;
  }

  .draggable-user-wrap {
    display: inline-flex;
    cursor: grab;
  }

  .draggable-user-wrap:active {
    cursor: grabbing;
  }

  .chip-avatar-img {
    width: 100%;
    height: 100%;
    border-radius: var(--np-shape-corner-full);
    object-fit: cover;
  }

  .chip-avatar-initial {
    width: 100%;
    height: 100%;
    border-radius: var(--np-shape-corner-full);
    background: var(--np-color-secondary-container);
    color: var(--np-color-on-secondary-container);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    font-size: 0.75rem;
    font-weight: 600;
  }

  .empty-user-hint {
    font-size: 0.75rem;
    color: var(--np-color-on-surface-variant);
  }

  :global(.add-scene-pill-card) {
    flex: 0.4 1 0;
    min-width: 5.5rem;
    min-height: 6.5rem;
    --np-filled-card-container-shape: var(--np-shape-corner-full);
    --np-filled-card-container-color: var(--np-color-primary);
    border-radius: var(--np-shape-corner-full);
    background-color: var(--np-color-primary);
    color: var(--np-color-on-primary);
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .add-scene-pill-inner {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 0.25rem;
    color: var(--np-color-on-primary);
    font-weight: 600;
    font-size: 0.875rem;
  }

  :global(.destructive-menu-item) {
    color: var(--np-color-error);
    --np-item-label-text-color: var(--np-color-error);
    --np-item-leading-icon-color: var(--np-color-error);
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

  .scene-shake {
    animation: alht-scene-shake 0.42s cubic-bezier(0.36, 0.07, 0.19, 0.97) both;
    border-color: var(--np-color-error);
  }

  @keyframes alht-scene-shake {
    0%,
    100% {
      transform: translateX(0);
    }
    20%,
    60% {
      transform: translateX(-6px);
    }
    40%,
    80% {
      transform: translateX(6px);
    }
  }

  @media (width < 640px) {
    .existing-scenes-grid {
      grid-template-columns: 1fr;
    }
    .new-scene-flex-row {
      flex-direction: column;
    }
    :global(.add-scene-pill-card) {
      flex: none;
      min-height: 3.5rem;
    }
  }
</style>
