<script lang="ts">
  import { Button, Card, Switch, TextField } from "noph-ui";
  import { Icon } from "noph-ui/icons";
  import type { AlhalteApi } from "../../../lib/api";
  import { resolveAssetUrl } from "../../../lib/resolvers";

  interface Props {
    api: AlhalteApi;
    busy: boolean;
    canUseAssets: boolean;
    isEditMode: boolean;
    canManageOwnership: boolean;
    name: string;
    picture: string;
    icon: string;
    refUrl: string;
    hideStatus: boolean;
    initiativeInput: string | number | null;
    memo: string;
    ccfoliaStatus: string | null;
    showCcfoliaPaste: boolean;
    ccfoliaJsonText: string;
    onPickPicture: () => void;
    onPickIcon: () => void;
    onImportClipboard: () => void | Promise<void>;
    onApplyCcfoliaJson: (raw: string) => void | Promise<void>;
  }

  let {
    api,
    busy,
    canUseAssets,
    isEditMode,
    canManageOwnership,
    name = $bindable(""),
    picture = $bindable(""),
    icon = $bindable(""),
    refUrl = $bindable(""),
    hideStatus = $bindable(false),
    initiativeInput = $bindable<string | number | null>(""),
    memo = $bindable(""),
    ccfoliaStatus,
    showCcfoliaPaste = $bindable(false),
    ccfoliaJsonText = $bindable(""),
    onPickPicture,
    onPickIcon,
    onImportClipboard,
    onApplyCcfoliaJson,
  }: Props = $props();

  const pictureUrl = $derived(resolveAssetUrl(picture, api));
  const iconUrl = $derived(resolveAssetUrl(icon, api));
</script>

<!-- Hero 2-column profile layout -->
<div class="hero-profile-grid">
  <!-- Left: Tall standing picture picker -->
  <div class="standing-picker-wrap">
    <Card
      variant="outlined"
      class="standing-picture-card alht-media-card"
      aria-label="立ち絵を選択"
      onclick={() => {
        if (!busy && canUseAssets) onPickPicture();
      }}
    >
      {#if pictureUrl}
        <img
          class="standing-preview-img"
          src={pictureUrl}
          alt="立ち絵プレビュー"
        />
      {:else}
        <div class="standing-placeholder">
          <Icon>person</Icon>
          <span>立ち絵を選択</span>
        </div>
      {/if}
    </Card>
    {#if picture}
      <button
        type="button"
        class="corner-clear-badge"
        aria-label="立ち絵を削除"
        disabled={busy}
        onclick={(e) => {
          e.stopPropagation();
          picture = "";
        }}
      >
        <Icon>close</Icon>
      </button>
    {/if}
  </div>

  <!-- Right: Name + Icon, Ref URL, Hide Status, Initiative, ccfolia import -->
  <div class="hero-fields-col">
    <div class="name-icon-row">
      <div class="name-field-wrap">
        <TextField
          label="キャラ名"
          variant="outlined"
          bind:value={name}
          required
          disabled={busy}
        />
      </div>
      <div class="icon-picker-wrap">
        <Card
          variant="outlined"
          class="icon-image-picker-card alht-media-card"
          aria-label="アイコン画像を選択"
          onclick={() => {
            if (!busy && canUseAssets) onPickIcon();
          }}
        >
          {#if iconUrl}
            <img
              class="icon-picker-img"
              src={iconUrl}
              alt="キャラクターアイコン"
            />
          {:else}
            <div class="picker-placeholder">
              <span>アイコン</span>
            </div>
          {/if}
        </Card>
        {#if icon}
          <button
            type="button"
            class="corner-clear-badge"
            aria-label="アイコンを削除"
            disabled={busy}
            onclick={(e) => {
              e.stopPropagation();
              icon = "";
            }}
          >
            <Icon>close</Icon>
          </button>
        {/if}
      </div>
    </div>

    <TextField
      label="参照URL"
      type="url"
      variant="outlined"
      bind:value={refUrl}
      placeholder="https://..."
      disabled={busy}
    />

    <div class="hero-inline-row">
      <span class="hero-row-label">ステータスを秘匿</span>
      <Switch
        bind:selected={hideStatus}
        icons="both"
        aria-label="ステータスを秘匿"
        disabled={busy || (isEditMode && !canManageOwnership)}
      />
    </div>

    <div class="hero-inline-row">
      <span class="hero-row-label">イニシアチブ</span>
      <div class="initiative-field-wrap">
        <TextField
          aria-label="イニシアチブ"
          type="number"
          variant="outlined"
          bind:value={initiativeInput}
          disabled={busy}
        />
      </div>
    </div>

    <div class="ccfolia-row">
      {#if ccfoliaStatus}
        <span class="ccfolia-ok">{ccfoliaStatus}</span>
      {/if}
      <Button
        type="button"
        variant="tonal"
        size="s"
        disabled={busy}
        onclick={onImportClipboard}
      >
        ccfolia駒取り込み
      </Button>
    </div>
  </div>
</div>

{#if showCcfoliaPaste}
  <div class="ccfolia-paste-panel">
    <TextField
      type="textarea"
      label="ccfolia 駒 JSON"
      variant="outlined"
      minLines={3}
      maxLines={6}
      bind:value={ccfoliaJsonText}
      placeholder={'{"kind":"character","data":{"name":"..."}}'}
    />
    <div class="paste-confirm-row">
      <Button
        type="button"
        variant="text"
        size="s"
        onclick={() => (showCcfoliaPaste = false)}
      >
        閉じる
      </Button>
      <Button
        type="button"
        variant="filled"
        size="s"
        disabled={!ccfoliaJsonText.trim()}
        onclick={() => onApplyCcfoliaJson(ccfoliaJsonText)}
      >
        JSON から取り込む
      </Button>
    </div>
  </div>
{/if}

<!-- Memo -->
<TextField
  label="メモ"
  type="textarea"
  variant="outlined"
  minLines={3}
  maxLines={6}
  bind:value={memo}
  disabled={busy}
/>

<style>
  .hero-profile-grid {
    display: grid;
    grid-template-columns: minmax(7.5rem, 11rem) minmax(0, 1fr);
    gap: 1rem;
    align-items: stretch;
    min-width: 0;
  }

  .standing-picker-wrap {
    position: relative;
    display: flex;
    min-width: 0;
  }

  :global(.standing-picture-card) {
    width: 100%;
    height: 100%;
    min-height: 14rem;
    border-radius: var(--np-shape-corner-large, 16px);
    --np-outlined-card-container-shape: var(--np-shape-corner-large, 16px);
  }

  .standing-preview-img {
    width: 100%;
    height: 100%;
    max-height: 18rem;
    object-fit: contain;
    display: block;
  }

  .standing-placeholder {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 0.375rem;
    padding: 0.75rem;
    color: var(--np-color-on-surface-variant);
    font-size: 0.75rem;
    font-weight: 500;
    text-align: center;
  }

  .corner-clear-badge:disabled {
    opacity: 0.5;
    cursor: default;
  }

  .hero-fields-col {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    min-width: 0;
  }

  .name-icon-row {
    display: flex;
    align-items: stretch;
    gap: 0.625rem;
    min-width: 0;
  }

  .name-field-wrap {
    flex: 1 1 auto;
    min-width: 0;
  }

  .icon-picker-wrap {
    position: relative;
    flex: none;
    align-self: center;
    width: 3.5rem;
    height: 3.5rem;
    display: flex;
    align-items: center;
    justify-content: center;
  }

  :global(.icon-image-picker-card) {
    width: 3.5rem;
    height: 3.5rem;
    border-radius: var(--np-shape-corner-medium);
  }

  .icon-picker-img {
    width: 3.5rem;
    height: 3.5rem;
    object-fit: cover;
    object-position: center top;
    transition: transform var(--np-motion-expressive-fast-spatial, 200ms ease);
  }

  :global(.icon-image-picker-card:hover) .icon-picker-img {
    transform: scale(1.08);
  }

  .picker-placeholder {
    width: 100%;
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--np-color-on-surface-variant);
    font-size: 0.6875rem;
    font-weight: 500;
    text-align: center;
    line-height: 1.15;
    padding: 0.25rem;
    box-sizing: border-box;
  }

  .hero-inline-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    min-width: 0;
  }

  .hero-row-label {
    font-size: 0.9375rem;
    font-weight: 500;
    color: var(--np-color-on-surface);
  }

  .initiative-field-wrap {
    width: 6.5rem;
    flex: none;
  }

  .ccfolia-row {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 0.5rem;
    flex-wrap: wrap;
    margin-top: auto;
  }

  .ccfolia-ok {
    font-size: 0.75rem;
    color: var(--np-color-primary);
    font-weight: 500;
    margin-inline-end: auto;
  }

  .ccfolia-paste-panel {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    padding: 0.75rem;
    border-radius: var(--np-shape-corner-medium);
    background: var(--np-color-surface-container-low);
  }

  .paste-confirm-row {
    display: flex;
    justify-content: flex-end;
    gap: 0.5rem;
  }

  @media (width < 600px) {
    .hero-profile-grid {
      grid-template-columns: 1fr;
    }
    :global(.standing-picture-card) {
      min-height: 9rem;
      max-height: 12rem;
    }
    .standing-preview-img {
      max-height: 11rem;
    }
  }
</style>
