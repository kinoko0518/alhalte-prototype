<script lang="ts">
  import { Button, Dialog, TextField } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import type { AlhalteApi } from '../../lib/api';
  import { inspectRoomZipAccounts, remapRoomZipAccounts } from '../../lib/orfevre';
  import { serializeRoomMeta } from '../../lib/resolvers';
  import type { SessionInfo } from '../../lib/types';

  interface ZipAccountEntry {
    oldId: string;
    oldName: string;
    targetId: string;
    targetLabel: string;
    lookupInput: string;
    lookupError: string | null;
    mode: 'self' | 'lookup' | 'keep' | 'remove';
  }

  interface Props {
    api: AlhalteApi;
    currentUser: SessionInfo | null;
    busy?: boolean;
    onImported: (roomId: string) => void;
    onError?: (message: string) => void;
  }

  let {
    api,
    currentUser,
    busy = $bindable(false),
    onImported,
    onError,
  }: Props = $props();

  let dialogOpen = $state(false);
  let pendingZipBytes = $state<Uint8Array | null>(null);
  let pendingZipName = $state('');
  let zipAccountEntries = $state<ZipAccountEntry[]>([]);
  let importError = $state<string | null>(null);

  /** Reads a selected `.zip` file, inspects accounts, and either opens the remap dialog or imports immediately. */
  export async function startFromFile(file: File): Promise<void> {
    if (!currentUser) return;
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
        dialogOpen = true;
      }
    } catch (err) {
      const msg = err instanceof Error ? err.message : '部屋 ZIP の読み込みに失敗しました';
      onError?.(msg);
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
      const inferredRoomName = pendingZipName.replace(/\.zip$/i, '').trim();
      const serializedMeta = inferredRoomName
        ? serializeRoomMeta({ name: inferredRoomName })
        : undefined;
      const { room_id } = await api.importRoom(remapped, serializedMeta || undefined);
      dialogOpen = false;
      pendingZipBytes = null;
      onImported(room_id);
    } catch (err) {
      const msg = err instanceof Error ? err.message : '部屋のインポートに失敗しました';
      importError = msg;
      if (!dialogOpen) {
        onError?.(msg);
      }
    } finally {
      busy = false;
    }
  }

  function closeDialog(): void {
    if (busy) return;
    dialogOpen = false;
    pendingZipBytes = null;
    importError = null;
  }
</script>

<Dialog
  bind:open={dialogOpen}
  headline="部屋 ZIP のインポート・アカウント移管"
  onclose={() => {
    if (!busy) {
      pendingZipBytes = null;
      importError = null;
    }
  }}
>
  <div class="import-dialog-body">
    <p class="import-summary">
      <strong>{pendingZipName}</strong> に含まれるアカウント ID の割り当てを確認してください（作成者の管理者権限は自動で担保されます）。
    </p>

    {#each zipAccountEntries as row, idx (row.oldId)}
      <div class="import-account-row">
        <div class="import-account-source">
          <span class="account-name">{row.oldName}</span>
          <span class="account-id">{row.oldId}</span>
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
          <div class="import-lookup-field">
            <TextField
              label="別ユーザーに差し替え"
              prefixText="@"
              variant="outlined"
              bind:value={row.lookupInput}
              placeholder="username"
              disabled={busy}
            />
          </div>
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

        {#if (row.mode === 'lookup' || row.mode === 'self') && row.targetLabel}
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
    <Button type="button" variant="outlined" disabled={busy} onclick={closeDialog}>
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

<style>
  .import-dialog-body {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: min(84vw, 32rem);
    max-height: 60vh;
    overflow-y: auto;
  }

  .import-summary {
    margin: 0;
    font-size: 0.875rem;
    color: var(--np-color-on-surface-variant);
    line-height: 1.5;
  }

  .import-account-row {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 12px;
    border-radius: var(--np-shape-corner-medium);
    background: var(--np-color-surface-container-low);
    border: 1px solid var(--np-color-outline-variant);
  }

  .import-account-source {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .account-name {
    font-size: 0.95rem;
    font-weight: 600;
    color: var(--np-color-on-surface);
  }

  .account-id {
    font-size: 0.78rem;
    color: var(--np-color-on-surface-variant);
    font-family: monospace;
    word-break: break-all;
  }

  .import-account-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .import-lookup-row {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .import-lookup-field {
    flex: 1;
    min-width: 0;
  }

  .import-lookup-field :global(*) {
    max-width: 100%;
  }

  .helper-caption {
    font-size: 0.8125rem;
    color: var(--np-color-on-surface-variant);
  }

  .import-row-error {
    font-size: 0.75rem;
    color: var(--np-color-error);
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
  }
</style>
