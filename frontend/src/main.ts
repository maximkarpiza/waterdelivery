import { createApp } from "vue";
import App from "./App.vue";
import MobileApp from "./MobileApp.vue";
import "./tailwind.css";
import "./style.css";
import "./redesign.css";
import "./mobile.css";

const isAndroid = /Android/i.test(navigator.userAgent);
if (isAndroid) {
  document.documentElement.classList.add("m-root");
  document.body.classList.add("m-body");
}
createApp(isAndroid ? MobileApp : App).mount("#app");
