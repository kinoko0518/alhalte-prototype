declare module '*.svelte' {
  import type { Component } from 'svelte';
  const component: Component<any, any, any>;
  export default component;
}

declare module '*.png' {
  const src: string;
  export default src;
}

declare module '*?raw' {
  const content: string;
  export default content;
}
