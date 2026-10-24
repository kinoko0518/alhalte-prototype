<script lang="ts">
  /**
   * Alias for CharacterManagementTab.svelte (Issue #300).
   */
  import CharacterManagementTab from './CharacterManagementTab.svelte';

  let props = $props();
</script>

<CharacterManagementTab {...props} />
