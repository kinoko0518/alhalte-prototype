<script lang="ts" module>
  export interface EditableEmotionRow {
    id: number;
    label: string;
    icon: string;
  }
</script>

<script lang="ts">
  import { Button, IconButton, TextField } from "noph-ui";
  import { Icon } from "noph-ui/icons";
  import type { AlhalteApi } from "../../../lib/api";
  import { resolveAssetUrl } from "../../../lib/resolvers";

  interface Props {
    api: AlhalteApi;
    busy: boolean;
    canUseAssets: boolean;
    emotionRows: EditableEmotionRow[];
    chatPaletteText: string;
    onAddEmotionRow: () => void;
    onRemoveEmotionRow: (id: number) => void;
    onPickEmotionAsset: (rowId: number) => void;
  }

  let {
    api,
    busy,
    canUseAssets,
    emotionRows = $bindable<EditableEmotionRow[]>([]),
    chatPaletteText = $bindable(""),
    onAddEmotionRow,
    onRemoveEmotionRow,
    onPickEmotionAsset,
  }: Props = $props();
</script>

<!-- Dynamic Emotions Rows -->
<div class="dynamic-group">
  <div class="dynamic-group-header">
    <span class="field-label">表情差分</span>
    <Button
      type="button"
      variant="tonal"
      size="s"
      disabled={busy}
      onclick={onAddEmotionRow}
    >
      {#snippet start()}<Icon>add</Icon>{/snippet}
      表情追加
    </Button>
  </div>

  {#each emotionRows as row (row.id)}
    {@const emotionUrl = resolveAssetUrl(row.icon, api)}
    <div class="dynamic-row emotion-row">
      <TextField
        label="表情名"
        variant="outlined"
        bind:value={row.label}
        disabled={busy}
      />
      <div class="emotion-tin-cell">
        {#if emotionUrl}
          <img
            class="emotion-preview-img"
            src={emotionUrl}
            alt={row.label || "表情アイコン"}
          />
        {/if}
        {#if canUseAssets}
          <Button
            type="button"
            variant="outlined"
            size="s"
            disabled={busy}
            onclick={() => onPickEmotionAsset(row.id)}
          >
            {#snippet start()}<Icon>face</Icon>{/snippet}
            画像選択
          </Button>
        {/if}
      </div>
      <IconButton
        type="button"
        variant="text"
        aria-label="表情行を削除"
        disabled={busy}
        onclick={() => onRemoveEmotionRow(row.id)}
      >
        <Icon>delete</Icon>
      </IconButton>
    </div>
  {/each}
</div>

<!-- Chat Palette -->
<TextField
  label="チャットパレット"
  type="textarea"
  variant="outlined"
  minLines={3}
  maxLines={8}
  bind:value={chatPaletteText}
  disabled={busy}
/>

<style>
  .field-label {
    font-size: 0.8125rem;
    font-weight: 600;
    color: var(--np-color-on-surface-variant);
  }

  .dynamic-group {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    min-width: 0;
  }

  .dynamic-group-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem;
  }

  .dynamic-row {
    display: grid;
    gap: 0.5rem;
    align-items: center;
    min-width: 0;
  }

  .emotion-row {
    grid-template-columns: minmax(0, 1fr) auto auto;
  }

  .emotion-tin-cell {
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }

  .emotion-preview-img {
    width: 2.25rem;
    height: 2.25rem;
    border-radius: var(--np-shape-corner-full);
    object-fit: cover;
  }

  @media (width < 600px) {
    .emotion-row {
      grid-template-columns: 1fr;
    }
  }
</style>
