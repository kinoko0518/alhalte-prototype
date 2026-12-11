<script lang="ts">
  import { Button, Dialog, TextField } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import { AlhalteApiError, type AlhalteApi } from '../../lib/api';
  import type { SessionInfo } from '../../lib/types';
  import { encodeIconToWebpBase64 } from '../../utils/image';

  interface Props {
    open?: boolean;
    api: AlhalteApi;
    user: SessionInfo;
    onUpdated?: (updated: SessionInfo) => void | Promise<void>;
  }

  let {
    open = $bindable(false),
    api,
    user,
    onUpdated,
  }: Props = $props();

  let dispname = $state('');
  let nextIconBase64 = $state<string | undefined>(undefined);
  let iconPreviewUrl = $state<string | null>(null);
  let iconChanged = $state(false);
  let saving = $state(false);
  let errorMessage = $state<string | null>(null);
  let iconFileInput = $state<HTMLInputElement | undefined>(undefined);

  let wasOpen = false;
  $effect(() => {
    if (open && !wasOpen) {
      dispname = user.dispname;
      nextIconBase64 = undefined;
      iconPreviewUrl = null;
      iconChanged = false;
      errorMessage = null;
      saving = false;
    }
    wasOpen = open;
  });

  const displayedIconUrl = $derived(
    iconChanged
      ? iconPreviewUrl
      : user.icon
        ? api.downloadUrl(user.icon)
        : null,
  );

  async function handleIconFileChange(event: Event): Promise<void> {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    errorMessage = null;
    try {
      const { base64, dataUrl } = await encodeIconToWebpBase64(file);
      nextIconBase64 = base64;
      iconPreviewUrl = dataUrl;
      iconChanged = true;
    } catch (err) {
      errorMessage =
        err instanceof Error ? err.message : 'アイコン画像の変換に失敗しました';
    } finally {
      input.value = '';
    }
  }

  function handleClearIcon(): void {
    nextIconBase64 = undefined;
    iconPreviewUrl = null;
    iconChanged = true;
  }

  async function handleSave(): Promise<void> {
    if (saving) return;
    const trimmed = dispname.trim();
    if (!trimmed) {
      errorMessage = '表示名を入力してください';
      return;
    }

    saving = true;
    errorMessage = null;
    try {
      const updated = await api.updateAccount({
        dispname: trimmed,
        ...(iconChanged ? { icon: nextIconBase64 ?? '' } : {}),
      });
      await onUpdated?.(updated);
      open = false;
    } catch (err) {
      if (err instanceof AlhalteApiError) {
        errorMessage = err.body || err.message;
      } else {
        errorMessage =
          err instanceof Error
            ? err.message
            : 'アカウント設定の更新に失敗しました';
      }
    } finally {
      saving = false;
    }
  }
</script>

<Dialog bind:open headline="アカウント設定" class="account-settings-dialog">
  <form
    class="account-settings-form"
    onsubmit={(event) => {
      event.preventDefault();
      void handleSave();
    }}
  >
    <div class="account-identity-row">
      <span class="account-username-chip">@{user.username}</span>
    </div>

    <TextField
      label="表示名"
      variant="outlined"
      bind:value={dispname}
      required
      disabled={saving}
      class="account-dispname-field"
    />

    <div class="icon-picker-section">
      <div class="icon-upload-row">
        <div class="icon-preview-box">
          {#if displayedIconUrl}
            <img
              class="avatar-preview"
              src={displayedIconUrl}
              alt={dispname || user.dispname}
            />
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
            disabled={saving}
            onclick={() => iconFileInput?.click()}
          >
            {#snippet start()}<Icon>upload</Icon>{/snippet}
            アイコンを変更
          </Button>
          {#if displayedIconUrl}
            <Button
              type="button"
              variant="text"
              class="clear-icon-btn"
              disabled={saving}
              onclick={handleClearIcon}
            >
              {#snippet start()}<Icon>delete</Icon>{/snippet}
              アイコンを削除
            </Button>
          {/if}
        </div>
      </div>
      <p class="icon-caption">512×512 WebP に自動変換されます</p>
    </div>

    {#if errorMessage}
      <div class="error-banner" role="alert">
        <Icon>error</Icon>
        <span>{errorMessage}</span>
      </div>
    {/if}
  </form>

  {#snippet actions()}
    <Button
      type="button"
      variant="outlined"
      disabled={saving}
      onclick={() => {
        open = false;
      }}
    >
      キャンセル
    </Button>
    <Button
      type="button"
      variant="filled"
      disabled={saving || !dispname.trim()}
      onclick={() => void handleSave()}
    >
      保存
    </Button>
  {/snippet}
</Dialog>

<style>
  :global(.account-settings-dialog) {
    --np-dialog-container-min-width: min(88vw, 26rem);
  }

  .account-settings-form {
    display: flex;
    flex-direction: column;
    gap: 1rem;
    padding-top: 0.25rem;
  }

  .account-identity-row {
    display: flex;
    align-items: center;
  }

  .account-username-chip {
    display: inline-flex;
    align-items: center;
    padding: 0.25rem 0.75rem;
    border-radius: var(--np-shape-corner-full);
    background: var(--np-color-surface-container-high);
    color: var(--np-color-on-surface-variant);
    font-size: 0.8125rem;
    font-family: monospace;
  }

  :global(.account-dispname-field) {
    width: 100%;
  }

  .icon-picker-section {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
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
    width: 3.5rem;
    height: 3.5rem;
    border-radius: var(--np-shape-corner-full);
    object-fit: cover;
    display: flex;
    align-items: center;
    justify-content: center;
    background: var(--np-color-primary-container);
    color: var(--np-color-on-primary-container);
    font-size: 1.5rem;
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

  :global(.clear-icon-btn) {
    --np-button-label-text-color: var(--np-color-error);
  }

  .icon-caption {
    margin: 0;
    font-size: 0.75rem;
    color: var(--np-color-on-surface-variant);
  }

  .error-banner {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    padding: 0.75rem 0.875rem;
    border-radius: var(--np-shape-corner-medium);
    background: var(--np-color-error-container);
    color: var(--np-color-on-error-container);
    font-size: 0.875rem;
    line-height: 1.4;
  }
</style>
