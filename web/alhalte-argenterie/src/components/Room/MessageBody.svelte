<script lang="ts">
  import type { ChatMessage } from '../../lib/types';

  interface Props {
    msg: Pick<ChatMessage, 'renderedHtml' | 'content'>;
  }

  let { msg }: Props = $props();
</script>

<div class="message-body">
  {#if msg.renderedHtml}
    {@html msg.renderedHtml}
  {:else}
    {msg.content}
  {/if}
</div>
