<script lang="ts">
  import markBlack from '../../../assets/mark-black.png';
  import markWhite from '../../../assets/mark-white.png';

  interface Props {
    /** Resolved avatar image URL; falls back to the Alhalte "A" mark when absent or broken. */
    src?: string | null;
    alt?: string;
    class?: string;
  }

  let { src = '', alt = '', class: className = '' }: Props = $props();

  let imgFailed = $state(false);

  $effect(() => {
    void src;
    imgFailed = false;
  });

  const resolvedSrc = $derived(src?.trim() ?? '');
</script>

<span class={['alht-entity-avatar', className]}>
  {#if resolvedSrc && !imgFailed}
    <img
      class="alht-entity-avatar-img"
      src={resolvedSrc}
      {alt}
      draggable="false"
      onerror={() => {
        imgFailed = true;
      }}
    />
  {:else}
    <img
      class="alht-entity-avatar-mark alht-logo-light"
      src={markBlack}
      alt={alt || 'Alhalte'}
      draggable="false"
    />
    <img
      class="alht-entity-avatar-mark alht-logo-dark"
      src={markWhite}
      alt={alt || 'Alhalte'}
      draggable="false"
    />
  {/if}
</span>

<style>
  .alht-entity-avatar {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 100%;
    height: 100%;
    border-radius: inherit;
    overflow: hidden;
    background-color: var(--np-color-surface-container-highest);
    flex-shrink: 0;
  }

  .alht-entity-avatar-img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    object-position: center top;
    display: block;
  }

  .alht-entity-avatar-mark {
    width: 66%;
    height: 66%;
    object-fit: contain;
    user-select: none;
    pointer-events: none;
  }
</style>
