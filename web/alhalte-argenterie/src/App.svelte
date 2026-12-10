<script lang="ts">
  import { onMount } from 'svelte';
  import HomeScreen from './components/Home/HomeScreen.svelte';
  import RoomView from './components/Room/RoomView.svelte';
  import { AlhalteApi } from './lib/api';

  interface Props {
    initialPath?: string;
    api?: AlhalteApi;
  }

  let { initialPath, api = new AlhalteApi() }: Props = $props();

  function parseRoomFromPath(pathname: string): string | null {
    const m = /^\/banquette\/([0-9a-fA-F]{32})\/?$/.exec(pathname);
    return m ? m[1].toLowerCase() : null;
  }

  let navOverride = $state<string | null>(null);
  const currentPath = $derived(
    navOverride ?? initialPath ?? (typeof window !== 'undefined' ? window.location.pathname : '/'),
  );
  const activeRoomId = $derived(parseRoomFromPath(currentPath));

  function navigate(path: string) {
    navOverride = path;
    if (typeof window !== 'undefined' && window.location.pathname !== path) {
      window.history.pushState({}, '', path);
    }
  }

  onMount(() => {
    const onPopState = () => {
      navOverride = window.location.pathname;
    };
    window.addEventListener('popstate', onPopState);
    return () => window.removeEventListener('popstate', onPopState);
  });
</script>

{#if activeRoomId}
  <RoomView
    roomId={activeRoomId}
    {api}
    onNavigateHome={() => navigate('/')}
  />
{:else}
  <HomeScreen
    {api}
    onNavigateRoom={(roomId) => navigate(`/banquette/${roomId}`)}
  />
{/if}
