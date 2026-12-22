<script lang="ts">
  import { Divider, MenuItem } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import AdaptiveMenu from '../../ui/AdaptiveMenu.svelte';

  interface Props {
    open?: boolean;
    anchor?: HTMLElement | null;
    isPortrait: boolean;
    canManageSceneSettings: boolean;
    canManageTabSettings: boolean;
    onShare: () => void | Promise<void>;
    onOpenSceneSettings?: () => void;
    onOpenTabSettings?: () => void;
    onExport: (scope: 'scene' | 'room', format: 'html' | 'toml' | 'zip') => void;
  }

  let {
    open = $bindable(false),
    anchor = null,
    isPortrait,
    canManageSceneSettings,
    canManageTabSettings,
    onShare,
    onOpenSceneSettings,
    onOpenTabSettings,
    onExport,
  }: Props = $props();

  const showSceneSettings = $derived(Boolean(canManageSceneSettings && onOpenSceneSettings));
  const showTabSettings = $derived(Boolean(canManageTabSettings && onOpenTabSettings));
</script>

<AdaptiveMenu
  bind:open
  {anchor}
  portrait={isPortrait}
  headline="メニュー"
  ariaLabel="シーン・タブ・ログ出力メニュー"
  placement="bottom-end"
>
  <MenuItem onclick={onShare}>
    {#snippet start()}<Icon>share</Icon>{/snippet}
    共有
  </MenuItem>

  {#if showSceneSettings || showTabSettings}
    <Divider />
    {#if showSceneSettings}
      <MenuItem
        onclick={() => {
          open = false;
          onOpenSceneSettings?.();
        }}
      >
        {#snippet start()}<Icon>tune</Icon>{/snippet}
        シーン設定
      </MenuItem>
    {/if}
    {#if showTabSettings}
      <MenuItem
        onclick={() => {
          open = false;
          onOpenTabSettings?.();
        }}
      >
        {#snippet start()}<Icon>tab</Icon>{/snippet}
        タブ設定
      </MenuItem>
    {/if}
  {/if}

  <Divider />
  <MenuItem onclick={() => onExport('scene', 'html')}>
    {#snippet start()}<Icon>code</Icon>{/snippet}
    シーンHTML出力
  </MenuItem>
  <MenuItem onclick={() => onExport('room', 'html')}>
    {#snippet start()}<Icon>code</Icon>{/snippet}
    全体HTML出力
  </MenuItem>
  <Divider />
  <MenuItem onclick={() => onExport('room', 'zip')}>
    {#snippet start()}<Icon>folder_zip</Icon>{/snippet}
    部屋zip出力
  </MenuItem>
</AdaptiveMenu>
