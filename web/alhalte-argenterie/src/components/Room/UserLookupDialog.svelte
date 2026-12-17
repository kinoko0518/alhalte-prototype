<script lang="ts">
  import { Button, Dialog, IconButton, LinearProgress, TextField } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import { AlhalteApiError, type AlhalteApi } from '../../lib/api';
  import { resolveInitial } from '../../lib/resolvers';
  import type { UserProfile } from '../../lib/types';

  interface Props {
    open?: boolean;
    api: AlhalteApi;
    busy?: boolean;
    headline?: string;
    onConfirm: (profile: UserProfile) => void | Promise<void>;
  }

  let {
    open = $bindable(false),
    api,
    busy = false,
    headline = 'ユーザの追加',
    onConfirm,
  }: Props = $props();

  let lookupUsername = $state('');
  let lookupLoading = $state(false);
  let lookupResult = $state<UserProfile | null>(null);
  let lookupError = $state<string | null>(null);
  let submitting = $state(false);
  let lookupDebounceTimer: ReturnType<typeof setTimeout> | null = null;

  function clearDebounce(): void {
    if (lookupDebounceTimer !== null) {
      clearTimeout(lookupDebounceTimer);
      lookupDebounceTimer = null;
    }
  }

  $effect(() => {
    if (open) {
      lookupUsername = '';
      lookupResult = null;
      lookupError = null;
      lookupLoading = false;
      submitting = false;
      clearDebounce();
    }
    return () => clearDebounce();
  });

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
      lookupResult = await api.lookupUser(clean);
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
    clearDebounce();
    const clean = lookupUsername.trim().replace(/^@+/, '').toLowerCase();
    if (/^[a-z0-9_]{3,32}$/.test(clean)) {
      lookupDebounceTimer = setTimeout(() => {
        void runUserLookup(clean);
      }, 250);
    }
  }

  async function handleConfirm(): Promise<void> {
    if (!lookupResult || busy || submitting) return;
    submitting = true;
    lookupError = null;
    try {
      await onConfirm(lookupResult);
      open = false;
    } catch (err) {
      lookupError = err instanceof Error ? err.message : 'ユーザの追加に失敗しました';
    } finally {
      submitting = false;
    }
  }
</script>

<Dialog bind:open {headline}>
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
            {resolveInitial(lookupResult.dispname || lookupResult.username)}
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
    <Button type="button" variant="outlined" onclick={() => (open = false)}>
      キャンセル
    </Button>
    <Button
      type="button"
      variant="filled"
      disabled={busy || submitting || !lookupResult}
      onclick={handleConfirm}
    >
      確定
    </Button>
  {/snippet}
</Dialog>

<style>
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
    flex-shrink: 0;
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
