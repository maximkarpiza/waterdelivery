import * as L from "leaflet";
import { setWorkerUrl } from "maplibre-gl";
import workerUrl from "maplibre-gl/dist/maplibre-gl-worker.mjs?worker&url";
import { maplibreGL } from "@maplibre/maplibre-gl-leaflet";
import mapStyleUrl from "./map-style.json?url";
import type {
  LatLng,
  Point,
  SortRow,
} from "../../bindings/waterdelivery/desktop/internal/routesort/models";

setWorkerUrl(workerUrl);

let map: L.Map | null = null;
let mapContainer: HTMLElement | null = null;
let stopsLayer: L.LayerGroup | null = null;

function ensureMap(): L.Map | null {
  if (!mapContainer) return null;
  if (!map) {
    map = L.map(mapContainer, { zoomControl: true, maxZoom: 19 });
    maplibreGL({ style: mapStyleUrl }).addTo(map);
    stopsLayer = L.layerGroup().addTo(map);
    map.setView([48.0, 37.8], 11);
  }
  return map;
}

function pin(
  text: string,
  cls: string,
  color?: string,
  dx = 0,
  dy = 0,
): L.DivIcon {
  const styles: string[] = [];
  if (color) styles.push(`background:${color}`);
  if (dx || dy) styles.push(`transform:translate(${dx}px,${dy}px)`);
  const style = styles.length ? ` style="${styles.join(";")}"` : "";
  return L.divIcon({
    html: `<div class="pin ${cls}"${style}>${text}</div>`,
    className: "pin-wrap",
    iconSize: [28, 28],
    iconAnchor: [14, 14],
  });
}

export function initMap(container: HTMLElement) {
  mapContainer = container;
  ensureMap();
}

export function destroyMap() {
  if (map) {
    map.remove();
    map = null;
  }
  stopsLayer = null;
  mapContainer = null;
}

export type RunView = {
  rows: SortRow[];
  start: Point | null;
  end: Point | null;
  geometry: LatLng[];
  color: string;
  runNo: number;
};

export type MapFocus = { lat: number; lon: number; label: string };

export type ManualMapView = {
  runIndex: number;
  picked: string[]; // stop keys in the chosen visit order
  total: number; // selectable stops in the run
};

export type LinkMapView = {
  runIndex: number;
  anchor: string | null; // stop key of the address the next one is attached to
};

export type MapRenderOptions = {
  keepView?: boolean;
  fitRun?: number;
  manual?: ManualMapView | null;
  link?: LinkMapView | null;
  onStopClick?: (runIndex: number, row: SortRow) => void;
};

export function manualStopKey(row: SortRow): string {
  return `${row.extra ? "x" : "s"}:${row.number}`;
}

function escHtml(s: string): string {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
}

export function renderRunsMap(
  runs: RunView[],
  focus?: MapFocus | null,
  options: MapRenderOptions = {},
) {
  const m = ensureMap();
  if (!m) return;
  m.invalidateSize();
  stopsLayer?.clearLayers();
  const bounds: L.LatLngExpression[] = [];
  const runBounds: L.LatLngExpression[][] = runs.map(() => []);
  const addBounds = (ri: number, point: L.LatLngExpression) => {
    bounds.push(point);
    runBounds[ri].push(point);
  };
  const manual = options.manual ?? null;
  const link = options.link ?? null;

  runs.forEach((run, runIndex) => {
    const manualActive = !!manual && manual.runIndex === runIndex;
    const linkActive = !!link && link.runIndex === runIndex;
    const active = manualActive || linkActive;
    const dimmed = (!!manual || !!link) && !active;
    const pickedOrder = new Map<string, number>();
    if (manualActive && manual) {
      manual.picked.forEach((key, i) => pickedOrder.set(key, i));
    }

    // Road route through the current order. In manual mode the line of the
    // run being rebuilt is dimmed; the dashed preview shows the new chain.
    if (run.geometry && run.geometry.length > 1) {
      L.polyline(
        run.geometry.map((p) => [p.lat, p.lon] as [number, number]),
        {
          color: run.color,
          weight: 4,
          opacity: manualActive ? 0.15 : dimmed ? 0.35 : 0.75,
        },
      ).addTo(stopsLayer!);
    }

    // Stops that share one point would overlap and only the top marker could
    // be clicked, so spread them around the point in click-active modes.
    const coordCount = new Map<string, number>();
    if (active) {
      for (const row of run.rows) {
        if (row.status === "clarify" || (!row.lat && !row.lon)) continue;
        const k = `${row.lat.toFixed(5)},${row.lon.toFixed(5)}`;
        coordCount.set(k, (coordCount.get(k) ?? 0) + 1);
      }
    }
    const coordSeen = new Map<string, number>();

    for (let i = 0; i < run.rows.length; i++) {
      const row = run.rows[i];
      if (row.status === "clarify") continue;
      if (!row.lat && !row.lon) continue;

      const key = manualStopKey(row);
      const order = manualActive ? pickedOrder.get(key) : undefined;
      const isAnchor = linkActive && link?.anchor === key;
      let dx = 0;
      let dy = 0;
      if (active) {
        const ck = `${row.lat.toFixed(5)},${row.lon.toFixed(5)}`;
        const total = coordCount.get(ck) ?? 1;
        if (total > 1) {
          const idx = coordSeen.get(ck) ?? 0;
          coordSeen.set(ck, idx + 1);
          // Keep at least a pin's width between neighbours on the circle.
          const spread = Math.max(
            22,
            Math.min(46, Math.ceil(16 / Math.sin(Math.PI / total))),
          );
          const angle = -Math.PI / 2 + (2 * Math.PI * idx) / total;
          dx = Math.round(Math.cos(angle) * spread);
          dy = Math.round(Math.sin(angle) * spread);
        }
      }

      let text = String(i + 1);
      let cls = "pin-stop";
      if (manualActive) {
        cls += order === undefined ? " pin-unpicked" : " pin-picked";
        if (order !== undefined) text = String(order + 1);
      } else if (linkActive) {
        cls += isAnchor ? " pin-link-anchor" : " pin-linkable";
      }

      const marker = L.marker([row.lat, row.lon], {
        icon: pin(text, cls, run.color, dx, dy),
        interactive: !dimmed,
        opacity: dimmed ? 0.4 : 1,
        zIndexOffset: isAnchor
          ? 700
          : order !== undefined
            ? 700 - order
            : manualActive
              ? 200
              : linkActive
                ? 100
                : 0,
      });
      let tip: string;
      if (manualActive) {
        tip =
          order !== undefined
            ? `${row.address} — ${order + 1}-й в маршруте, нажми, чтобы убрать`
            : `${row.address} — нажми, чтобы добавить в маршрут`;
      } else if (linkActive) {
        tip = isAnchor
          ? `${row.address} — выбран, нажми на адрес, который идёт следом (или нажми снова, чтобы снять выбор)`
          : link?.anchor
            ? `${row.address} — нажми, чтобы поставить сразу после выбранного`
            : `${row.address} — нажми, чтобы выбрать этот адрес`;
      } else {
        tip = `${run.runNo}.${i + 1} ${row.address}`;
      }
      marker.bindTooltip(tip, { direction: "top" });
      if (active && options.onStopClick) {
        const onStopClick = options.onStopClick;
        marker.on("click", () => onStopClick(runIndex, row));
      }
      marker.addTo(stopsLayer!);
      addBounds(runIndex, [row.lat, row.lon]);
    }

    if (run.start) {
      L.marker([run.start.lat, run.start.lon], {
        icon: pin("С", "pin-start", run.color),
        interactive: !dimmed,
        opacity: dimmed ? 0.4 : 1,
      })
        .bindTooltip(`Рейс ${run.runNo}: старт — ${run.start.label}`, {
          direction: "top",
        })
        .addTo(stopsLayer!);
      addBounds(runIndex, [run.start.lat, run.start.lon]);
    }
    if (run.end) {
      L.marker([run.end.lat, run.end.lon], {
        icon: pin("Ф", "pin-depot", run.color),
        interactive: !dimmed,
        opacity: dimmed ? 0.4 : 1,
      })
        .bindTooltip(`Рейс ${run.runNo}: финиш — ${run.end.label}`, {
          direction: "top",
        })
        .addTo(stopsLayer!);
      addBounds(runIndex, [run.end.lat, run.end.lon]);
    }

    if (manualActive && manual) {
      const byKey = new Map<string, SortRow>();
      for (const row of run.rows) {
        if (row.status === "clarify" || (!row.lat && !row.lon)) continue;
        byKey.set(manualStopKey(row), row);
      }
      const chain: L.LatLngExpression[] = [];
      if (run.start) chain.push([run.start.lat, run.start.lon]);
      for (const key of manual.picked) {
        const row = byKey.get(key);
        if (row) chain.push([row.lat, row.lon]);
      }
      if (manual.total > 0 && manual.picked.length >= manual.total && run.end) {
        chain.push([run.end.lat, run.end.lon]);
      }
      if (chain.length > 1) {
        L.polyline(chain, {
          color: run.color,
          weight: 3,
          opacity: 0.95,
          dashArray: "6 8",
        }).addTo(stopsLayer!);
      }
    }
  });

  if (focus) {
    L.marker([focus.lat, focus.lon], {
      icon: L.divIcon({
        html: '<div class="pin pin-focus">★</div>',
        className: "pin-wrap",
        iconSize: [34, 34],
        iconAnchor: [17, 17],
      }),
      zIndexOffset: 1000,
    })
      .bindTooltip(escHtml(focus.label), { direction: "top", offset: [0, -14] })
      .openTooltip()
      .addTo(stopsLayer!);
    m.setView([focus.lat, focus.lon], 17);
  } else if (!options.keepView) {
    let target = bounds;
    if (
      options.fitRun !== undefined &&
      runBounds[options.fitRun] &&
      runBounds[options.fitRun].length
    ) {
      target = runBounds[options.fitRun];
    }
    if (target.length) {
      m.fitBounds(L.latLngBounds(target).pad(0.15), { maxZoom: 15 });
    }
  }
  setTimeout(() => m.invalidateSize(), 60);
}
