<script lang="ts" module>
  export interface EditableStatusRow {
    id: number;
    label: string;
    value: string | number | null;
    max: string | number | null;
  }

  export interface EditableParamRow {
    id: number;
    label: string;
    value: string | number | null;
  }
</script>

<script lang="ts">
  import { Button, IconButton, TextField } from "noph-ui";
  import { Icon } from "noph-ui/icons";

  interface Props {
    busy: boolean;
    statusRows: EditableStatusRow[];
    paramRows: EditableParamRow[];
    onAddStatusRow: () => void;
    onRemoveStatusRow: (id: number) => void;
    onAddParamRow: () => void;
    onRemoveParamRow: (id: number) => void;
  }

  let {
    busy,
    statusRows = $bindable<EditableStatusRow[]>([]),
    paramRows = $bindable<EditableParamRow[]>([]),
    onAddStatusRow,
    onRemoveStatusRow,
    onAddParamRow,
    onRemoveParamRow,
  }: Props = $props();
</script>

<!-- Dynamic Status Rows -->
<div class="dynamic-group">
  <div class="dynamic-group-header">
    <span class="field-label">ステータス</span>
    <Button
      type="button"
      variant="tonal"
      size="s"
      disabled={busy}
      onclick={onAddStatusRow}
    >
      {#snippet start()}<Icon>add</Icon>{/snippet}
      ステータス追加
    </Button>
  </div>

  {#each statusRows as row (row.id)}
    <div class="dynamic-row status-row">
      <TextField
        label="項目名"
        variant="outlined"
        bind:value={row.label}
        disabled={busy}
      />
      <TextField
        label="現在値"
        type="number"
        variant="outlined"
        bind:value={row.value}
        disabled={busy}
      />
      <TextField
        label="最大値"
        type="number"
        variant="outlined"
        bind:value={row.max}
        disabled={busy}
      />
      <IconButton
        type="button"
        variant="text"
        aria-label="ステータス行を削除"
        disabled={busy}
        onclick={() => onRemoveStatusRow(row.id)}
      >
        <Icon>delete</Icon>
      </IconButton>
    </div>
  {/each}
</div>

<!-- Dynamic Parameter Rows -->
<div class="dynamic-group">
  <div class="dynamic-group-header">
    <span class="field-label">パラメータ</span>
    <Button
      type="button"
      variant="tonal"
      size="s"
      disabled={busy}
      onclick={onAddParamRow}
    >
      {#snippet start()}<Icon>add</Icon>{/snippet}
      パラメータ追加
    </Button>
  </div>

  {#each paramRows as row (row.id)}
    <div class="dynamic-row param-row">
      <TextField
        label="パラメータ名"
        variant="outlined"
        bind:value={row.label}
        disabled={busy}
      />
      <TextField
        label="値"
        variant="outlined"
        bind:value={row.value}
        disabled={busy}
      />
      <IconButton
        type="button"
        variant="text"
        aria-label="パラメータ行を削除"
        disabled={busy}
        onclick={() => onRemoveParamRow(row.id)}
      >
        <Icon>delete</Icon>
      </IconButton>
    </div>
  {/each}
</div>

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

  .status-row {
    grid-template-columns: minmax(0, 1.4fr) minmax(0, 1fr) minmax(0, 1fr) auto;
  }

  .param-row {
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) auto;
  }

  @media (width < 600px) {
    .status-row,
    .param-row {
      grid-template-columns: 1fr;
    }
  }
</style>
