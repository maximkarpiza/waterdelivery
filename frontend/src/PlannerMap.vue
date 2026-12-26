<template>
  <div ref="host" class="pm-host"></div>
</template>

<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, watch } from "vue";
import leafletCss from "leaflet/dist/leaflet.css?raw";
import maplibreCss from "maplibre-gl/dist/maplibre-gl.css?raw";
import {
  destroyMap,
  initMap,
  renderRunsMap,
  type LinkMapView,
  type ManualMapView,
  type RunView,
} from "./routesort/map";
import type { SortRow } from "../bindings/waterdelivery/desktop/internal/routesort/models";

const props = defineProps<{
  runs: RunView[];
  manual?: ManualMapView | null;
  link?: LinkMapView | null;
  onStopClick?: (runIndex: number, row: SortRow) => void;
}>();

const host = ref<HTMLElement | null>(null);
let ready = false;

const pinCss = `
.pm-map { width: 100%; height: 100%; min-height: 420px; border-radius: 12px; }
.leaflet-container { background: #0d1117; font: inherit; }
.pin-wrap { background: none; border: none; }
.pin {
  width: 28px; height: 28px; border-radius: 50%; display: grid; place-items: center;
  font-size: 12px; font-weight: 700; color: #fff; background: #2563eb;
  border: 2px solid #fff; box-shadow: 0 1px 4px rgba(16, 24, 40, 0.35);
}
.pin-start { background: #d97706; }
.pin-depot { background: #15803d; }
.pin-unpicked { opacity: 0.5; border-style: dashed; cursor: pointer; }
.pin-picked { border-color: #fff; cursor: pointer; box-shadow: 0 0 0 3px rgba(255,255,255,.85), 0 2px 6px rgba(0,0,0,.5); }
.pin-linkable { cursor: pointer; }
.pin-link-anchor { cursor: pointer; border-color: #fff; box-shadow: 0 0 0 4px rgba(251,191,36,.95), 0 2px 8px rgba(0,0,0,.55); }
.pin-focus { background: #f43f5e; font-size: 17px; width: 34px; height: 34px; }
`;

function ensureMap() {
  if (ready || !host.value) return;
  const shadow = host.value.attachShadow({ mode: "open" });
  const style = document.createElement("style");
  style.textContent = [leafletCss, maplibreCss, pinCss].join("\n");
  shadow.appendChild(style);
  const el = document.createElement("div");
  el.className = "pm-map";
  shadow.appendChild(el);
  initMap(el);
  ready = true;
}

function draw(keepView = false) {
  if (!ready) return;
  renderRunsMap(props.runs, null, {
    keepView,
    manual: props.manual ?? null,
    link: props.link ?? null,
    onStopClick: props.onStopClick,
  });
}

function startDrawing() {
  ensureMap();
  window.setTimeout(() => draw(false), 60);
}

onMounted(() => {
  startDrawing();
});

watch(
  () => props.runs,
  () => {
    if (ready) window.setTimeout(() => draw(false), 30);
  },
  { deep: true },
);

watch(
  () => [props.manual, props.link],
  () => {
    if (ready) draw(true);
  },
  { deep: true },
);

onBeforeUnmount(() => {
  destroyMap();
  ready = false;
});
</script>

<style scoped>
.pm-host {
  display: block;
  width: 100%;
  height: 100%;
  min-height: 420px;
}
</style>
