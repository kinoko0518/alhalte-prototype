import 'noph-ui/defaultTheme';
import { mount } from 'svelte';
import App from './App.svelte';
import { applyMaterialYouFromArgb, DEFAULT_SEED_ARGB } from './lib/materialYou';

applyMaterialYouFromArgb(DEFAULT_SEED_ARGB);

const target = document.getElementById('app');
if (target) {
  mount(App, { target });
}
