<script lang="ts">
  import { MenuItem } from 'noph-ui';
  import type { AlhalteApi } from '../../../lib/api';
  import { resolveAssetUrl, resolveUserDisplayName } from '../../../lib/resolvers';
  import type { RoomStore } from '../../../lib/roomStore.svelte';
  import type { CharacterView } from '../../../lib/types';
  import type { MenuPlacement } from '../../../utils/menuPosition';
  import AdaptiveMenu from '../../ui/AdaptiveMenu.svelte';
  import EntityAvatar from '../../ui/EntityAvatar.svelte';

  interface Props {
    open?: boolean;
    anchor?: HTMLElement | undefined;
    portrait?: boolean;
    placement?: MenuPlacement;
    manual?: boolean;
    store: RoomStore;
    api?: AlhalteApi;
    character: CharacterView | null | undefined;
    onTransferred?: (targetName: string, targetUserId: string) => void;
    onError?: (message: string) => void;
  }

  let {
    open = $bindable(false),
    anchor,
    portrait = false,
    placement = 'top-start',
    manual = false,
    store,
    api,
    character,
    onTransferred,
    onError,
  }: Props = $props();

  let transferring = $state(false);

  const memberEntries = $derived.by(() => {
    const uids = new Set<string>([
      ...(store.roomMembers ?? []).map((m) => m.user_id.toLowerCase()),
      ...(store.roomMemberUserIds ?? []).map((u) => u.toLowerCase()),
      ...(character?.ownerUserIds ?? []).map((u) => u.toLowerCase()),
    ]);
    const ownerSet = new Set((character?.ownerUserIds ?? []).map((u) => u.toLowerCase()));
    return [...uids]
      .filter((uid) => uid.length > 0)
      .sort()
      .map((uid) => {
        const profile = store.userProfiles[uid];
        const label = resolveUserDisplayName(profile, uid.slice(0, 8));
        const iconUrl = profile?.icon ? resolveAssetUrl(profile.icon, api) : '';
        return {
          userId: uid,
          label,
          iconUrl,
          isOwner: ownerSet.has(uid),
        };
      });
  });

  $effect(() => {
    if (!open) return;
    void store.refreshRoomMembers?.();
    void store.resolveUserProfiles?.(memberEntries.map((m) => m.userId));
  });

  async function handleSelectMember(userId: string, label: string): Promise<void> {
    if (!character || transferring) return;
    open = false;
    transferring = true;
    try {
      await store.transferCharacterOwnership(character.manifestId, userId);
      onTransferred?.(label, userId);
    } catch (err) {
      onError?.(err instanceof Error ? err.message : '所有権の移管に失敗しました');
    } finally {
      transferring = false;
    }
  }
</script>

<AdaptiveMenu
  bind:open
  {anchor}
  {portrait}
  headline="所有権を移管"
  ariaLabel="所有権を移管"
  {placement}
  {manual}
  options={{ offset: 6, estimatedWidth: 220, estimatedHeight: 220 }}
>
  {#if memberEntries.length === 0}
    <MenuItem disabled>移管先のメンバーがいません</MenuItem>
  {:else}
    {#each memberEntries as member (member.userId)}
      <MenuItem
        role="menuitemradio"
        selected={member.isOwner}
        disabled={transferring || member.isOwner}
        onclick={() => void handleSelectMember(member.userId, member.label)}
      >
        {#snippet avatar()}
          <span class="transfer-member-avatar">
            <EntityAvatar src={member.iconUrl} alt={member.label} />
          </span>
        {/snippet}
        {member.label}
      </MenuItem>
    {/each}
  {/if}
</AdaptiveMenu>

<style>
  .transfer-member-avatar {
    width: 100%;
    height: 100%;
    border-radius: var(--np-shape-corner-full);
    display: inline-flex;
  }
</style>
