import { createApp } from "vue";
import App from "./App.vue";
import MobileApp from "./MobileApp.vue";
import "./style.css";
import "./redesign.css";
import "./mobile.css";

const isAndroid = /Android/i.test(navigator.userAgent);
if (isAndroid) document.body.classList.add("m-body");
createApp(isAndroid ? MobileApp : App).mount("#app");
