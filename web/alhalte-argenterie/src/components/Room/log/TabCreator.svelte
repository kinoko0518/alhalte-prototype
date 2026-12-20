<script lang="ts">
  import { Button, IconButton, InputChip, MenuItem, Switch, TextField } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import AdaptiveMenu from '../../ui/AdaptiveMenu.svelte';
  import type { UserProfile } from '../../../lib/types';
  import type { CreateTabPayload } from './Panel.svelte';

  interface Props {
    open?: boolean;
    scope?: 'local' | 'global';
    anchor?: HTMLElement | null;
    isPortrait?: boolean;
    participantPool?: UserProfile[];
    onCreateTab?: (payload: CreateTabPayload) => void | Promise<void>;
  }

  let {
    open = $bindable(false),
    scope = 'local',
    anchor = null,
    isPortrait = false,
    participantPool = [],
    onCreateTab,
  }: Props = $props();

  let newTabName = $state('');
  let newTabSecret = $state(false);
  let addedParticipantIds = $state<string[]>([]);
  let creatingTab = $state(false);

  let participantAddBtnEl = $state<HTMLElement | undefined>(undefined);
  let participantPickerOpen = $state(false);

  let wasOpen = false;
  $effect.pre(() => {
    if (open && !wasOpen) {
      newTabName = '';
      newTabSecret = false;
      addedParticipantIds = [];
      participantPickerOpen = false;
    }
    wasOpen = open;
  });

  const addedParticipants = $derived(
    addedParticipantIds.map(
      (id) =>
        participantPool.find((u) => u.user_id === id) ?? {
          user_id: id,
          username: id.slice(0, 8),
          dispname: id.slice(0, 8),
        },
    ),
  );

  const availableParticipants = $derived(
    participantPool.filter((u) => !addedParticipantIds.includes(u.user_id)),
  );

  const headline = $derived(
    scope === 'local' ? 'ローカルタブを作成' : 'グローバルタブを作成',
  );

  function addParticipant(userId: string): void {
    if (!addedParticipantIds.includes(userId)) {
      addedParticipantIds = [...addedParticipantIds, userId];
    }
    participantPickerOpen = false;
  }

  function removeParticipant(userId: string): void {
    addedParticipantIds = addedParticipantIds.filter((id) => id !== userId);
  }

  async function handleCreateTabConfirm(): Promise<void> {
    const trimmed = newTabName.trim();
    if (!trimmed || creatingTab) return;
    creatingTab = true;
    try {
      await onCreateTab?.({
        scope,
        name: trimmed,
        secret: newTabSecret,
        allowedUserIds: newTabSecret ? [...addedParticipantIds] : [],
      });
      open = false;
    } finally {
      creatingTab = false;
    }
  }
</script>

<AdaptiveMenu
  bind:open
  {anchor}
  portrait={isPortrait}
  role="dialog"
  {headline}
  ariaLabel={headline}
  placement={scope === 'local' ? 'bottom-start' : 'bottom-end'}
  options={{ estimatedWidth: 304, estimatedHeight: 320 }}
  class="create-tab-menu"
  onClose={() => {
    participantPickerOpen = false;
  }}
>
  <!-- Stop non-Escape keydowns so Menu's typeahead/arrow navigation does not hijack TextField typing -->
  <div
    class="create-tab-form"
    role="presentation"
    onkeydown={(e) => {
      if (e.key !== 'Escape') e.stopPropagation();
    }}
  >
    <TextField
      variant="outlined"
      label="タブ名"
      placeholder="例: 雑談"
      bind:value={newTabName}
      class="create-tab-input"
    />

    <div class="create-tab-secret-row">
      <span class="create-tab-secret-label">
        <Icon>lock</Icon>
        秘匿
      </span>
      <Switch bind:selected={newTabSecret} icons="selected" aria-label="秘匿" />
    </div>

    <div
      class={['participant-panel', !newTabSecret && 'participant-panel-disabled']}
      aria-disabled={!newTabSecret}
    >
      <div class="participant-panel-header">参加者</div>
      <div class="participant-chips">
        {#if addedParticipants.length === 0}
          <span class="participant-empty">
            {newTabSecret ? '右下の＋から参加者を追加' : '秘匿をオンにすると参加者を指定できます'}
          </span>
        {:else}
          {#each addedParticipants as user (user.user_id)}
            <InputChip
              label={user.dispname || user.username}
              disabled={!newTabSecret}
              removeAriaLabel={`${user.dispname || user.username} を削除`}
              onremove={() => removeParticipant(user.user_id)}
            />
          {/each}
        {/if}
      </div>
      <div class="participant-panel-footer">
        <IconButton
          bind:element={participantAddBtnEl}
          width="wide"
          size="m"
          variant="tonal"
          disabled={!newTabSecret}
          aria-label="参加者を追加"
          aria-expanded={participantPickerOpen}
          onclick={() => (participantPickerOpen = !participantPickerOpen)}
        >
          <Icon>add</Icon>
        </IconButton>
      </div>
    </div>

    <div class="create-tab-actions">
      <Button
        variant="filled"
        disabled={!newTabName.trim() || creatingTab}
        onclick={handleCreateTabConfirm}
      >
        作成
      </Button>
    </div>
  </div>
</AdaptiveMenu>

<!-- Participant Selector Menu -->
<AdaptiveMenu
  bind:open={participantPickerOpen}
  anchor={participantAddBtnEl ?? null}
  portrait={false}
  placement="top-end"
  options={{ estimatedWidth: 220, estimatedHeight: 200 }}
>
  {#if availableParticipants.length === 0}
    <MenuItem disabled>追加できるユーザーがいません</MenuItem>
  {:else}
    {#each availableParticipants as user (user.user_id)}
      <MenuItem onclick={() => addParticipant(user.user_id)}>
        {#snippet start()}<Icon>person</Icon>{/snippet}
        {user.dispname || user.username}
      </MenuItem>
    {/each}
  {/if}
</AdaptiveMenu>

<style>
  :global(.create-tab-menu) {
    width: 19rem;
    max-width: calc(100vw - 1rem);
  }

  .create-tab-form {
    display: flex;
    flex-direction: column;
    gap: 0.875rem;
    padding: 0.75rem 1rem;
  }

  :global(.create-tab-input) {
    width: 100%;
  }

  .create-tab-secret-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
  }

  .create-tab-secret-label {
    display: inline-flex;
    align-items: center;
    gap: 0.5rem;
    font-size: 0.9375rem;
    font-weight: 500;
    color: var(--np-color-on-surface);
  }

  .participant-panel {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    padding: 0.75rem;
    border-radius: var(--np-shape-corner-medium);
    background-color: var(--np-color-surface-container-low);
    border: 1px solid var(--np-color-outline-variant);
    transition: opacity var(--np-motion-expressive-fast-effects);
  }

  .participant-panel-disabled {
    opacity: 0.38;
    pointer-events: none;
  }

  .participant-panel-header {
    font-size: 0.75rem;
    font-weight: 600;
    color: var(--np-color-on-surface-variant);
  }

  .participant-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 0.375rem;
    min-height: 2rem;
    align-items: center;
  }

  .participant-empty {
    font-size: 0.8125rem;
    color: var(--np-color-on-surface-variant);
  }

  .participant-panel-footer {
    display: flex;
    justify-content: flex-end;
  }

  .create-tab-actions {
    display: flex;
    justify-content: flex-end;
  }
</style>
