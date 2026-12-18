import 'noph-ui/defaultTheme';
import './styles/shared.css';
import './styles/log-content.css';
import { mount } from 'svelte';
import App from './App.svelte';
import { restoreCachedMaterialYouTheme } from './lib/materialYou';

restoreCachedMaterialYouTheme();

const target = document.getElementById('app');
if (target) {
  mount(App, { target });
}
