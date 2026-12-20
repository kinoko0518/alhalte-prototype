import 'noph-ui/defaultTheme';
import './styles/shared.css';
import './styles/log-content.css';
import { mount } from 'svelte';
import App from './App.svelte';
import { restoreCachedMaterialYouTheme } from './lib/materialYou';
import { initOrfevreWasm } from './lib/orfevre';

restoreCachedMaterialYouTheme();

void initOrfevreWasm().then(() => {
  const target = document.getElementById('app');
  if (target) {
    mount(App, { target });
  }
});
