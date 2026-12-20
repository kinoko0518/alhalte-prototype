<script lang="ts">
  import { Divider, MenuItem } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import AdaptiveMenu from '../../ui/AdaptiveMenu.svelte';

  interface Props {
    open?: boolean;
    anchor?: HTMLElement | null;
    isPortrait: boolean;
    canManageScenePermissions: boolean;
    onShare: () => void | Promise<void>;
    onOpenScenePermissions?: () => void;
    onExport: (scope: 'scene' | 'room', format: 'html' | 'toml' | 'zip') => void;
  }

  let {
    open = $bindable(false),
    anchor = null,
    isPortrait,
    canManageScenePermissions,
    onShare,
    onOpenScenePermissions,
    onExport,
  }: Props = $props();
</script>

<AdaptiveMenu
  bind:open
  {anchor}
  portrait={isPortrait}
  headline="メニュー"
  ariaLabel="シーン・ログ出力メニュー"
  placement="bottom-end"
>
  <MenuItem onclick={onShare}>
    {#snippet start()}<Icon>share</Icon>{/snippet}
    共有
  </MenuItem>
  {#if canManageScenePermissions && onOpenScenePermissions}
    <MenuItem
      onclick={() => {
        open = false;
        onOpenScenePermissions();
      }}
    >
      {#snippet start()}<Icon>admin_panel_settings</Icon>{/snippet}
      権限設定
    </MenuItem>
  {/if}
  <Divider />
  <MenuItem onclick={() => onExport('scene', 'html')}>
    {#snippet start()}<Icon>code</Icon>{/snippet}
    シーンHTML出力
  </MenuItem>
  <MenuItem onclick={() => onExport('scene', 'toml')}>
    {#snippet start()}<Icon>description</Icon>{/snippet}
    シーンtoml出力
  </MenuItem>
  <MenuItem onclick={() => onExport('room', 'html')}>
    {#snippet start()}<Icon>code</Icon>{/snippet}
    全体HTML出力
  </MenuItem>
  <MenuItem onclick={() => onExport('room', 'zip')}>
    {#snippet start()}<Icon>folder_zip</Icon>{/snippet}
    部屋ZIP出力
  </MenuItem>
</AdaptiveMenu>
