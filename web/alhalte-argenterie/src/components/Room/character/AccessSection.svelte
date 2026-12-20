<script lang="ts">
  import { Button, Dialog } from "noph-ui";
  import { Icon } from "noph-ui/icons";
  import type { AlhalteApi } from "../../../lib/api";
  import type { RoomStore } from "../../../lib/roomStore.svelte";
  import type { CharacterView } from "../../../lib/types";
  import CharacterTransferMenu from "./TransferMenu.svelte";

  interface Props {
    store?: RoomStore;
    api: AlhalteApi;
    character: CharacterView;
    busy: boolean;
    deleteConfirmOpen?: boolean;
    transferMenuOpen?: boolean;
    transferAnchorEl?: HTMLElement | undefined;
    onConfirmDelete: () => void | Promise<void>;
    onTransferred: (targetName: string, targetUid: string) => void;
    onError: (msg: string) => void;
  }

  let {
    store,
    api,
    character,
    busy,
    deleteConfirmOpen = $bindable(false),
    transferMenuOpen = $bindable(false),
    transferAnchorEl = $bindable<HTMLElement | undefined>(undefined),
    onConfirmDelete,
    onTransferred,
    onError,
  }: Props = $props();
</script>

{#if store}
  <CharacterTransferMenu
    bind:open={transferMenuOpen}
    anchor={transferAnchorEl}
    portrait={false}
    placement="top-start"
    {store}
    {api}
    {character}
    {onTransferred}
    {onError}
  />
{/if}

<Dialog
  bind:open={deleteConfirmOpen}
  headline="キャラクターを削除"
  supportingText={`"${character.name}" を削除しますか？`}
>
  {#snippet icon()}
    <Icon class="char-delete-dialog-icon">delete</Icon>
  {/snippet}
  {#snippet actions()}
    <Button
      type="button"
      variant="text"
      disabled={busy}
      onclick={() => (deleteConfirmOpen = false)}
    >
      キャンセル
    </Button>
    <Button
      type="button"
      variant="filled"
      class="alht-destructive-btn"
      disabled={busy}
      onclick={onConfirmDelete}
    >
      削除
    </Button>
  {/snippet}
</Dialog>

<style>
  :global(.char-delete-dialog-icon) {
    color: var(--np-color-error);
  }
</style>
