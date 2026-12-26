<template>
  <div class="planner">
    <header class="planner-head">
      <div>
        <h2>Маршруты</h2>
        <p class="planner-sub">
          Планирование рейсов по заказам дня на основе RouteSort
        </p>
      </div>
      <div class="planner-datebar">
        <button
          class="btn small ghost"
          title="Предыдущий день"
          @click="shiftDate(-1)"
        >
          ‹
        </button>
        <input
          class="inp planner-date"
          type="date"
          :value="activeDate"
          @change="onDateChange"
        />
        <button
          class="btn small ghost"
          title="Следующий день"
          @click="shiftDate(1)"
        >
          ›
        </button>
        <button
          v-if="activeDate !== todayIso"
          class="btn small ghost"
          @click="emit('update:activeDate', todayIso)"
        >
          Сегодня
        </button>
      </div>
    </header>

    <div class="planner-cols">
      <aside ref="leftEl" class="planner-left">
        <section class="panel planner-card planner-orders-card">
          <div class="planner-card-head">
            <h3>Курьер и заказы</h3>
            <span class="muted">
              {{ selectedOrders.length }} / {{ candidateOrders.length }} ·
              {{ selectedBottles }} бут.
            </span>
          </div>
          <select v-model="selectedCourierId" class="inp">
            <option v-if="!couriers.length" value="">Нет курьеров</option>
            <option v-for="c in couriers" :key="c.id" :value="c.id">
              {{ c.name }}
            </option>
          </select>
          <div class="planner-order-tools">
            <input
              v-model="search"
              class="inp"
              placeholder="Поиск: адрес, район…"
            />
            <button class="btn small ghost" @click="selectAll">Все</button>
            <button class="btn small ghost" @click="clearSelection">
              Снять
            </button>
          </div>
          <div v-if="!couriers.length" class="empty-col">
            Нет подтверждённых курьеров
          </div>
          <div v-else-if="!candidateOrders.length" class="empty-col">
            На {{ fmtDateRu(activeDate) }} нет подходящих заказов
          </div>
          <div v-else-if="!visibleOrders.length" class="empty-col">
            Ничего не найдено
          </div>
          <div v-else class="planner-orders">
            <label
              v-for="o in visibleOrders"
              :key="o.id"
              class="planner-order"
              :class="{
                checked: isSelected(o.id),
                planned: usedIds.has(o.id),
              }"
            >
              <input
                type="checkbox"
                :checked="isSelected(o.id)"
                :disabled="usedIds.has(o.id)"
                @change="toggleOrder(o.id)"
              />
              <span class="planner-order-main">
                <b>{{ o.addressText || addressText(o) }}</b>
                <small>
                  {{ o.bottles }} бут. · {{ o.priceTotal }} ₽<template
                    v-if="orderDistrict(o)"
                  >
                    · {{ orderDistrict(o) }}</template
                  >
                </small>
              </span>
              <span class="pill" :class="statusClass(o.status)">
                {{ statusLabel(o.status) }}
              </span>
            </label>
          </div>
        </section>

        <div
          class="planner-split"
          :class="{ dragging: resizing }"
          title="Потяните, чтобы изменить высоту панелей; двойной клик — сброс"
          @pointerdown.prevent="startResize"
          @dblclick="resetSplit"
        ></div>

        <section
          ref="routeCard"
          class="panel planner-card planner-route-card"
          :style="
            routePanelHeight
              ? { height: routePanelHeight + 'px', flex: '0 0 auto' }
              : undefined
          "
        >
          <div class="planner-card-head">
            <h3>Рейс {{ plannedRuns.length + 1 }}</h3>
            <span class="muted">
              осталось: {{ unplannedOrders.length }} ·
              {{ unplannedBottles }} бут.
            </span>
          </div>
          <div class="planner-compact-row">
            <label>Начало</label>
            <input
              v-model="form.start"
              class="inp"
              list="planner-places"
              placeholder="склад / гараж"
              :title="
                autoStartFromDelivered && lastDeliveredOrder
                  ? 'Подставлено от последнего доставленного заказа'
                  : undefined
              "
              @input="autoStartFromDelivered = false"
            />
          </div>
          <div class="planner-compact-row">
            <label>Конец</label>
            <input
              v-model="form.end"
              class="inp"
              list="planner-places"
              placeholder="склад / гараж"
            />
            <button
              type="button"
              class="btn small ghost planner-eq-btn"
              title="Конец как начало"
              @click="form.end = form.start"
            >
              =
            </button>
          </div>
          <datalist id="planner-places">
            <option v-for="p in places" :key="p" :value="p" />
          </datalist>
          <div class="planner-compact-row">
            <label>Загрузка</label>
            <input
              v-model.number="form.load"
              type="number"
              min="1"
              class="inp planner-load-inp"
              title="Загрузка рейса, бутылей"
            />
            <label class="planner-inline-label">Город</label>
            <input
              v-model="form.city"
              class="inp planner-city-inp"
              placeholder="город"
            />
          </div>
          <div v-if="!places.length" class="planner-hint">
            Адреса старта и финиша не заданы —
            <button
              type="button"
              class="link-btn"
              @click="emit('open-settings')"
            >
              открыть настройки
            </button>
          </div>
          <div
            v-if="!plannedRuns.length && deliveredOrders.length"
            class="planner-hint"
          >
            Доставлено в рейсе: {{ deliveredOrders.length }} ·
            {{ deliveredBottles }} бут. — на новые останется
            {{ Math.max(0, Number(form.load) - deliveredBottles) }} бут.
          </div>
          <button
            class="btn primary wide planner-build-btn"
            :disabled="
              building || !unplannedOrders.length || !selectedCourierId
            "
            @click="buildRun"
          >
            <template v-if="building">Считаю рейс<WaitDots /></template>
            <template v-else>Собрать рейс</template>
          </button>
          <div v-if="plannerError" class="err" style="margin-top: 6px">
            {{ plannerError }}
          </div>
          <div v-if="plannerNotice" class="planner-notice">
            {{ plannerNotice }}
          </div>
        </section>
      </aside>

      <main class="planner-right">
        <div
          v-if="!plannedRuns.length && !pendingClarify.length"
          class="panel planner-empty"
        >
          <b>Составьте маршрут из заказов дня</b>
          <span>
            Выберите курьера и отметьте заказы слева, укажите начало, конец и
            загрузку — нажмите «Собрать рейс». Если заказов больше, чем влезает
            в рейс, следующий рейс соберётся из оставшихся.
          </span>
        </div>
        <template v-else>
          <div class="panel planner-toolbar">
            <span class="planner-total">
              Рейсов: <b>{{ plannedRuns.length }}</b> · заказов:
              <b>{{ totalOrderCount }}</b> · бутылей:
              <b>{{ totalBottleCount }}</b> · в пути:
              <b>{{ fmtDur(totalTime) }}</b> · пробег:
              <b>{{ fmtDist(totalDist) }}</b> · осталось:
              <b>{{ unplannedOrders.length }}</b>
            </span>
            <div class="row-actions">
              <button
                v-if="plannedRuns.length"
                class="btn small ghost"
                @click="openMap"
              >
                Карта
              </button>
              <button
                class="btn small primary"
                :disabled="!routedCount || applying || applied"
                @click="applyPlan"
              >
                <template v-if="applying">Применяю<WaitDots /></template>
                <template v-else-if="applied">Применено</template>
                <template v-else>Применить маршрут</template>
              </button>
            </div>
          </div>
          <div class="planner-runs">
            <article
              v-for="(run, ri) in plannedRuns"
              :key="run.id"
              class="panel planner-run"
            >
              <div class="planner-run-head">
                <div>
                  <b>Рейс {{ ri + 1 }}</b>
                  <span class="muted">
                    {{ run.params.start }} → {{ run.params.end }} · загрузка
                    {{ run.params.load }} бут. ·
                    {{ runOrderCount(ri, run) }} адр. ·
                    {{ runBottleCount(ri, run) }} бут.
                  </span>
                </div>
                <div class="row-actions">
                  <span class="muted">
                    {{ fmtDur(run.result.totalTime || 0) }} ·
                    {{ fmtDist(run.result.totalDist || 0) }}
                  </span>
                  <button
                    class="btn small ghost"
                    title="Удалить рейс и вернуть заказы в нераспределённые"
                    @click="removeRun(ri)"
                  >
                    ✕
                  </button>
                </div>
              </div>
              <div v-if="run.result.message" class="planner-run-msg">
                {{ run.result.message }}
              </div>
              <details
                v-if="ri === 0 && deliveredOrders.length"
                class="planner-delivered"
                open
              >
                <summary>
                  Уже доставлено в этом рейсе: {{ deliveredOrders.length }} адр.
                  · {{ deliveredBottles }} бут.
                </summary>
                <div class="planner-delivered-list">
                  <div
                    v-for="o in deliveredOrders"
                    :key="o.id"
                    class="planner-stop planner-stop-done"
                  >
                    <span class="planner-stop-no done">✓</span>
                    <div class="planner-stop-body">
                      <b>{{ o.addressText || addressText(o) }}</b>
                      <small>
                        {{ o.bottles }} бут.<template v-if="o.routeSeq">
                          · №{{ o.routeSeq }}</template
                        >
                      </small>
                    </div>
                  </div>
                </div>
              </details>
              <div class="planner-stops">
                <template
                  v-for="(row, rindex) in run.result.rows || []"
                  :key="row.number + '-' + row.status + '-' + rindex"
                >
                  <div v-if="row.status === 'ok'" class="planner-stop">
                    <span class="planner-stop-no">{{
                      okIndex(run, rindex)
                    }}</span>
                    <div class="planner-stop-body">
                      <b>{{ row.address }}</b>
                      <small>
                        {{ row.qty }} бут.<template
                          v-if="row.label && row.label !== row.address"
                        >
                          · {{ row.label }}</template
                        >
                      </small>
                    </div>
                    <span class="planner-leg muted">
                      {{
                        row.sameVisit
                          ? "там же"
                          : fmtDur(row.legDuration || 0) +
                            " · " +
                            fmtDist(row.legDistance || 0)
                      }}
                    </span>
                    <div class="planner-stop-actions">
                      <button
                        class="btn small ghost"
                        :disabled="
                          reordering === ri || okIndex(run, rindex) <= 1
                        "
                        title="Выше"
                        @click="moveStop(ri, rindex, -1)"
                      >
                        ↑
                      </button>
                      <button
                        class="btn small ghost"
                        :disabled="
                          reordering === ri ||
                          okIndex(run, rindex) >= okCount(run)
                        "
                        title="Ниже"
                        @click="moveStop(ri, rindex, 1)"
                      >
                        ↓
                      </button>
                    </div>
                  </div>
                  <div v-else class="planner-clarify">
                    <span>
                      ⚠ {{ row.address }} —
                      {{ row.note || "уточните адрес" }}
                    </span>
                    <button
                      class="btn small ghost"
                      @click="openClarify(row, ri)"
                    >
                      Уточнить
                    </button>
                  </div>
                </template>
              </div>
            </article>

            <article v-if="pendingClarify.length" class="panel planner-run">
              <div class="planner-run-head">
                <b>Не удалось точно распознать адреса</b>
              </div>
              <div
                v-for="row in pendingClarify"
                :key="row.number"
                class="planner-clarify"
              >
                <span>
                  ⚠ {{ row.address }} — {{ row.note || "уточните адрес" }}
                </span>
                <button class="btn small ghost" @click="openClarify(row, null)">
                  Уточнить
                </button>
              </div>
            </article>
          </div>
        </template>
      </main>
    </div>

    <!-- Карта маршрутов -->
    <div v-if="mapOpen" class="modal-bg">
      <div class="modal planner-map-modal">
        <h3>
          Карта маршрутов
          <button class="x" @click="closeMap">✕</button>
        </h3>
        <div class="planner-map-controls">
          <div class="planner-map-row">
            <div
              v-if="(mapManual || mapLink) && plannedRuns.length > 1"
              class="planner-map-run"
            >
              <label>Рейс</label>
              <select
                v-model.number="mapRun"
                class="inp"
                @change="onMapRunChange"
              >
                <option
                  v-for="(run, i) in plannedRuns"
                  :key="run.id"
                  :value="i"
                >
                  Рейс {{ i + 1 }}
                </option>
              </select>
            </div>
            <button
              class="btn small"
              :class="{ primary: mapManual }"
              :disabled="mapSelectableTotal < 2 || reordering !== null"
              @click="toggleMapManual"
            >
              {{ mapManual ? "Отменить сборку" : "Собрать вручную" }}
            </button>
            <button
              class="btn small"
              :class="{ primary: mapLink }"
              :disabled="mapSelectableTotal < 2 || reordering !== null"
              @click="toggleMapLink"
            >
              {{ mapLink ? "Отменить выбор" : "Указать следующий" }}
            </button>
            <button
              v-if="mapLink && mapLinkAnchor"
              class="btn small ghost"
              @click="mapLinkAnchor = null"
            >
              Сбросить выбор
            </button>
            <template v-if="mapManual">
              <button
                class="btn small ghost"
                :disabled="!mapPicked.length || reordering !== null"
                @click="undoMapPick"
              >
                Убрать последний
              </button>
              <button
                class="btn small ghost"
                :disabled="!mapPicked.length || reordering !== null"
                @click="clearMapPicks"
              >
                Очистить
              </button>
              <button
                class="btn small primary"
                :disabled="
                  mapPicked.length !== mapSelectableTotal ||
                  mapSelectableTotal === 0 ||
                  reordering !== null
                "
                @click="applyMapManualOrder"
              >
                <template v-if="reordering !== null"
                  >Пересчитываю<WaitDots
                /></template>
                <template v-else>Применить порядок</template>
              </button>
            </template>
          </div>
          <p class="planner-map-hint">{{ mapHintText }}</p>
          <p v-if="mapNotice" class="planner-map-notice">{{ mapNotice }}</p>
        </div>
        <div class="planner-map-wrap">
          <PlannerMap
            :runs="mapRuns"
            :manual="mapManualView"
            :link="mapLinkView"
            :on-stop-click="handleMapStopClick"
          />
        </div>
      </div>
    </div>

    <!-- Уточнение адреса -->
    <div v-if="clarifyRow" class="modal-bg">
      <div class="modal narrow">
        <h3>
          Уточнить адрес
          <button class="x" @click="closeClarify">✕</button>
        </h3>
        <p class="hint">
          {{
            clarifyRow.note ||
            "Адрес не распознан точно. Выберите вариант или введите точный адрес."
          }}
        </p>
        <div class="field" style="margin-top: 10px">
          <label>Адрес</label>
          <div class="row">
            <input
              v-model="clarifyInput"
              class="inp"
              placeholder="точный адрес"
              @keyup.enter="saveClarify"
            />
            <button
              type="button"
              class="btn small ghost"
              :disabled="clarifyLoading"
              @click="searchClarify"
            >
              Найти
            </button>
          </div>
        </div>
        <div v-if="clarifyLoading" class="planner-notice">
          Ищу варианты<WaitDots />
        </div>
        <div v-else-if="clarifySugs.length" class="planner-suggest">
          <button
            v-for="(p, i) in clarifySugs"
            :key="i"
            type="button"
            class="planner-suggest-item"
            @click="clarifyInput = p.label"
          >
            <span>{{ p.label }}</span>
            <small>
              {{ p.city }}{{ p.city && p.country ? ", " : "" }}{{ p.country }}
            </small>
          </button>
        </div>
        <div v-if="clarifyError" class="err" style="margin-top: 8px">
          {{ clarifyError }}
        </div>
        <div class="modal-foot">
          <div class="grow"></div>
          <button class="btn ghost" @click="closeClarify">Отмена</button>
          <button
            class="btn primary"
            :disabled="clarifySaving"
            @click="saveClarify"
          >
            <template v-if="clarifySaving">Сохраняю<WaitDots /></template>
            <template v-else>Сохранить</template>
          </button>
        </div>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import {
  computed,
  onBeforeUnmount,
  onMounted,
  reactive,
  ref,
  watch,
} from "vue";
import * as Rs from "../bindings/waterdelivery/desktop/service";
import type {
  PlanOrder,
  PlanRequest,
  PlanResult,
  Point,
  SortRow,
} from "../bindings/waterdelivery/desktop/internal/routesort/models";
import WaitDots from "./WaitDots.vue";
import PlannerMap from "./PlannerMap.vue";
import { manualStopKey, type RunView } from "./routesort/map";

type AnyObj = Record<string, any>;
type RunParams = { start: string; end: string; load: number; city: string };
type PlannedRun = {
  id: string;
  courierId: string;
  params: RunParams;
  result: PlanResult;
};

const props = defineProps<{
  activeDate: string;
  orders: AnyObj[];
  couriers: AnyObj[];
  addresses: AnyObj[];
  places: string[];
  city: string;
  geoapifyKey: string;
  groupRadius: number;
  saveOrders: (updates: AnyObj[], message?: string) => Promise<void>;
}>();

const emit = defineEmits<{
  (e: "update:activeDate", value: string): void;
  (e: "open-settings"): void;
}>();

const RUN_COLORS = [
  "#3b82f6",
  "#22c55e",
  "#f59e0b",
  "#a855f7",
  "#f43f5e",
  "#06b6d4",
  "#84cc16",
  "#f97316",
];
const STATUS_LABELS: Record<string, string> = {
  new: "новый",
  assigned: "назначен",
  sent: "отправлен",
  received: "принят",
  viewed: "просмотрен",
};
const FORM_KEY = "wd-planner-form.v1";
const SPLIT_KEY = "wd-planner-split.v1";

const todayIso = localIso(new Date());
const selectedCourierId = ref(props.couriers[0]?.id || "");
const search = ref("");
const selectedIds = ref<string[]>([]);
const seenCandidateIds = new Set<string>();
const plannedRuns = ref<PlannedRun[]>([]);
const pendingClarify = ref<SortRow[]>([]);
const building = ref(false);
const applying = ref(false);
const applied = ref(false);
const reordering = ref<number | null>(null);
const plannerError = ref("");
const plannerNotice = ref("");
const mapOpen = ref(false);
const mapRun = ref(0);
const mapManual = ref(false);
const mapPicked = ref<string[]>([]);
const mapLink = ref(false);
const mapLinkAnchor = ref<string | null>(null);
const mapNotice = ref("");
const form = reactive<RunParams>({
  start: props.places[0] || "",
  end: props.places[0] || "",
  load: 50,
  city: props.city || "",
});
const leftEl = ref<HTMLElement | null>(null);
const routeCard = ref<HTMLElement | null>(null);
const routePanelHeight = ref<number | null>(null);
const resizing = ref(false);
let stopResize: (() => void) | null = null;

try {
  const saved = Number(localStorage.getItem(SPLIT_KEY));
  if (Number.isFinite(saved) && saved >= 150) routePanelHeight.value = saved;
} catch {
  /* ignore */
}

function clampRouteHeight(h: number): number {
  const total = leftEl.value?.clientHeight || 0;
  const max = total > 0 ? Math.max(160, total - 190) : 9999;
  return Math.min(max, Math.max(150, Math.round(h)));
}

function startResize(e: PointerEvent) {
  const el = routeCard.value;
  if (!el) return;
  const startY = e.clientY;
  const startH = el.offsetHeight;
  resizing.value = true;
  const onMove = (ev: PointerEvent) => {
    routePanelHeight.value = clampRouteHeight(startH - (ev.clientY - startY));
  };
  const onUp = () => {
    resizing.value = false;
    window.removeEventListener("pointermove", onMove);
    window.removeEventListener("pointerup", onUp);
    stopResize = null;
    try {
      if (routePanelHeight.value)
        localStorage.setItem(SPLIT_KEY, String(routePanelHeight.value));
    } catch {
      /* ignore */
    }
  };
  stopResize = onUp;
  window.addEventListener("pointermove", onMove);
  window.addEventListener("pointerup", onUp);
}
function resetSplit() {
  routePanelHeight.value = null;
  try {
    localStorage.removeItem(SPLIT_KEY);
  } catch {
    /* ignore */
  }
}
onBeforeUnmount(() => {
  stopResize?.();
});

function localIso(d: Date): string {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}
function fmtDateRu(iso: string): string {
  const p = String(iso || "").split("-");
  return p.length === 3 ? `${p[2]}.${p[1]}.${p[0]}` : iso;
}
function fmtDur(sec: number): string {
  const min = Math.round((sec || 0) / 60);
  return min >= 60 ? `${Math.floor(min / 60)} ч ${min % 60} мин` : `${min} мин`;
}
function fmtDist(m: number): string {
  return m >= 1000 ? `${(m / 1000).toFixed(1)} км` : `${Math.round(m)} м`;
}
function statusLabel(s: string): string {
  return STATUS_LABELS[s] || s;
}
function statusClass(s: string): string {
  if (s === "new") return "warn";
  if (["sent", "received", "viewed"].includes(s)) return "ok";
  return "";
}
function addressText(o: AnyObj): string {
  const a = props.addresses.find((x) => x.id === o.addressId);
  return a?.canonical || o.addressText || "";
}
function orderDistrict(o: AnyObj): string {
  if (o.district) return o.district;
  const a = props.addresses.find((x) => x.id === o.addressId);
  if (!a?.districtId) return "";
  return String(a.districtName || a.district || "");
}

function restoreForm() {
  try {
    const raw = localStorage.getItem(FORM_KEY);
    if (!raw) return;
    const s = JSON.parse(raw);
    if (s && typeof s === "object") {
      if (typeof s.start === "string") form.start = s.start;
      if (typeof s.end === "string") form.end = s.end;
      if (Number.isFinite(Number(s.load)) && Number(s.load) > 0)
        form.load = Number(s.load);
      if (typeof s.city === "string") form.city = s.city;
    }
  } catch {
    /* ignore */
  }
}
restoreForm();
if (!form.start) form.start = props.places[0] || "";
if (!form.end) form.end = props.places[0] || "";
if (!form.city) form.city = props.city || "";
watch(
  () => [form.start, form.end, form.load, form.city],
  () => {
    try {
      localStorage.setItem(
        FORM_KEY,
        JSON.stringify({
          start: form.start,
          end: form.end,
          load: form.load,
          city: form.city,
        }),
      );
    } catch {
      /* storage optional */
    }
  },
);
watch(
  () => props.city,
  (v) => {
    if (!form.city) form.city = v || "";
  },
);
watch(
  () => props.places,
  (list) => {
    if (!form.start && list?.length) form.start = list[0];
    if (!form.end && list?.length) form.end = list[0];
  },
);

watch(
  () => props.couriers,
  (list) => {
    if (!list.some((c) => c.id === selectedCourierId.value)) {
      selectedCourierId.value = list[0]?.id || "";
    }
  },
);

const candidateOrders = computed<AnyObj[]>(() => {
  const cid = selectedCourierId.value;
  if (!cid) return [];
  return props.orders
    .filter((o) => {
      if (o.deleted || o.deliveryDate !== props.activeDate) return false;
      if (["cancelled", "delivered"].includes(o.status)) return false;
      if (o.courierId === cid) return true;
      if (!o.courierId) return ["new", "assigned"].includes(o.status);
      return false;
    })
    .sort(
      (a, b) =>
        (Number(a.routeSeq) || 999) - (Number(b.routeSeq) || 999) ||
        (Number(a.createdAt) || 0) - (Number(b.createdAt) || 0),
    );
});

const visibleOrders = computed(() => {
  const q = search.value.trim().toLowerCase().replace(/ё/g, "е");
  if (!q) return candidateOrders.value;
  return candidateOrders.value.filter((o) => {
    const hay = `${o.addressText || addressText(o)} ${orderDistrict(o)}`
      .toLowerCase()
      .replace(/ё/g, "е");
    return hay.includes(q);
  });
});

const selectedOrders = computed(() =>
  candidateOrders.value.filter((o) => selectedIds.value.includes(o.id)),
);
const selectedBottles = computed(() =>
  selectedOrders.value.reduce((n, o) => n + (Number(o.bottles) || 0), 0),
);
const routedIds = computed(() => {
  const set = new Set<string>();
  for (const run of plannedRuns.value) {
    for (const row of run.result.rows || []) {
      if (row.status === "ok") set.add(row.number);
    }
  }
  return set;
});
const usedIds = computed(() => {
  const set = new Set<string>(routedIds.value);
  for (const run of plannedRuns.value) {
    for (const row of run.result.rows || []) set.add(row.number);
  }
  for (const row of pendingClarify.value) set.add(row.number);
  return set;
});
const unplannedOrders = computed(() =>
  selectedOrders.value.filter((o) => !usedIds.value.has(o.id)),
);
const unplannedBottles = computed(() =>
  unplannedOrders.value.reduce((n, o) => n + (Number(o.bottles) || 0), 0),
);
const routedCount = computed(() => routedIds.value.size);
const totalOrderCount = computed(
  () =>
    routedCount.value +
    (plannedRuns.value.length ? deliveredOrders.value.length : 0),
);
const totalBottleCount = computed(() => {
  let sum = plannedRuns.value.length ? deliveredBottles.value : 0;
  for (const run of plannedRuns.value) {
    for (const row of run.result.rows || []) {
      if (row.status === "ok") sum += Number(row.qty) || 0;
    }
  }
  return sum;
});
function runOkBottles(run: PlannedRun): number {
  let sum = 0;
  for (const row of run.result.rows || []) {
    if (row.status === "ok") sum += Number(row.qty) || 0;
  }
  return sum;
}
function runOrderCount(ri: number, run: PlannedRun): number {
  return okCount(run) + (ri === 0 ? deliveredOrders.value.length : 0);
}
function runBottleCount(ri: number, run: PlannedRun): number {
  return runOkBottles(run) + (ri === 0 ? deliveredBottles.value : 0);
}
const totalTime = computed(() =>
  plannedRuns.value.reduce((n, r) => n + (Number(r.result.totalTime) || 0), 0),
);
const totalDist = computed(() =>
  plannedRuns.value.reduce((n, r) => n + (Number(r.result.totalDist) || 0), 0),
);
const mapRuns = computed<RunView[]>(() =>
  plannedRuns.value.map((run, i) => ({
    rows: (run.result.rows || []) as SortRow[],
    start: (run.result.start || null) as Point | null,
    end: (run.result.end || null) as Point | null,
    geometry: run.result.geometry || [],
    color: RUN_COLORS[i % RUN_COLORS.length],
    runNo: i + 1,
  })),
);

function selectableMapRows(run: PlannedRun | undefined): SortRow[] {
  return (run?.result.rows || []).filter(
    (r) => r.status !== "clarify" && !!(r.lat || r.lon),
  );
}
const currentMapRun = computed(() => plannedRuns.value[mapRun.value]);
const mapSelectableTotal = computed(
  () => selectableMapRows(currentMapRun.value).length,
);
const mapManualView = computed(() =>
  mapManual.value && currentMapRun.value
    ? {
        runIndex: mapRun.value,
        picked: mapPicked.value,
        total: mapSelectableTotal.value,
      }
    : null,
);
const mapLinkView = computed(() =>
  mapLink.value && currentMapRun.value
    ? { runIndex: mapRun.value, anchor: mapLinkAnchor.value }
    : null,
);
const mapHintText = computed(() => {
  if (!plannedRuns.value.length) {
    return "Сначала соберите рейс — на карте появятся маршруты.";
  }
  const total = mapSelectableTotal.value;
  if (mapManual.value) {
    return mapPicked.value.length === total && total > 0
      ? "Все адреса выбраны. Нажмите «Применить порядок» — время и линия маршрута пересчитаются."
      : `Нажимайте на адреса на карте в порядке объезда. Повторный клик убирает адрес. Выбрано ${mapPicked.value.length} из ${total}.`;
  }
  if (mapLink.value) {
    const anchor = selectableMapRows(currentMapRun.value).find(
      (r) => manualStopKey(r) === mapLinkAnchor.value,
    );
    return anchor
      ? `Выбран «${anchor.address}». Нажмите на адрес, который должен идти сразу за ним — остальные адреса не перестраиваются.`
      : `Нажмите на адрес, за которым нужно закрепить следующий адрес (рейс ${mapRun.value + 1}). Остальные адреса не перестраиваются.`;
  }
  if (total < 2) {
    return "В этом рейсе меньше двух адресов — менять порядок нечего.";
  }
  return "Порядок объезда можно менять стрелками в списке или собрать заново кликами по карте.";
});

function resetMapModes() {
  mapManual.value = false;
  mapPicked.value = [];
  mapLink.value = false;
  mapLinkAnchor.value = null;
  mapNotice.value = "";
  const max = Math.max(0, plannedRuns.value.length - 1);
  if (mapRun.value > max) mapRun.value = max;
}
function openMap() {
  resetMapModes();
  mapRun.value = 0;
  mapOpen.value = true;
}
function closeMap() {
  mapOpen.value = false;
  resetMapModes();
}
function onMapRunChange() {
  mapPicked.value = [];
  mapLinkAnchor.value = null;
  mapNotice.value = "";
}
function toggleMapManual() {
  if (mapManual.value) {
    mapManual.value = false;
    mapPicked.value = [];
    mapNotice.value = "";
    return;
  }
  if (mapSelectableTotal.value < 2) return;
  mapManual.value = true;
  mapLink.value = false;
  mapLinkAnchor.value = null;
  mapPicked.value = [];
  mapNotice.value = "";
}
function toggleMapLink() {
  if (mapLink.value) {
    mapLink.value = false;
    mapLinkAnchor.value = null;
    mapNotice.value = "";
    return;
  }
  if (mapSelectableTotal.value < 2) return;
  mapLink.value = true;
  mapManual.value = false;
  mapPicked.value = [];
  mapLinkAnchor.value = null;
  mapNotice.value = "";
}
function undoMapPick() {
  mapPicked.value = mapPicked.value.slice(0, -1);
}
function clearMapPicks() {
  mapPicked.value = [];
}
function handleMapStopClick(runIndex: number, row: SortRow) {
  if (runIndex !== mapRun.value) return;
  if (mapLink.value) {
    void handleMapLink(row);
    return;
  }
  if (!mapManual.value) return;
  const key = manualStopKey(row);
  const arr = mapPicked.value.slice();
  const at = arr.indexOf(key);
  if (at >= 0) arr.splice(at, 1);
  else arr.push(key);
  mapPicked.value = arr;
}
function moveAfterRows(
  rows: SortRow[],
  anchor: SortRow,
  target: SortRow,
): SortRow[] {
  const without = rows.filter((r) => r !== target);
  const at = without.indexOf(anchor);
  if (at < 0) return rows.slice();
  const out = without.slice();
  out.splice(at + 1, 0, target);
  return out;
}
async function handleMapLink(row: SortRow) {
  const key = manualStopKey(row);
  if (!mapLinkAnchor.value) {
    mapLinkAnchor.value = key;
    mapNotice.value = "";
    return;
  }
  if (mapLinkAnchor.value === key) {
    mapLinkAnchor.value = null;
    return;
  }
  const run = currentMapRun.value;
  if (!run) return;
  const rows = run.result.rows || [];
  const anchor = rows.find((r) => manualStopKey(r) === mapLinkAnchor.value);
  const target = rows.find((r) => manualStopKey(r) === key);
  mapLinkAnchor.value = null;
  if (!anchor || !target) return;
  const ordered = moveAfterRows(rows, anchor, target);
  if (
    ordered.map((r) => r.number).join("|") ===
    rows.map((r) => r.number).join("|")
  ) {
    mapNotice.value = `«${target.address}» уже идёт сразу за «${anchor.address}»`;
    return;
  }
  const ok = await reorderRunRows(mapRun.value, ordered);
  if (ok) {
    mapNotice.value = `«${target.address}» теперь идёт сразу за «${anchor.address}»`;
  }
}
async function applyMapManualOrder() {
  if (!mapManual.value) return;
  const run = currentMapRun.value;
  if (!run) return;
  const rows = run.result.rows || [];
  const byKey = new Map<string, SortRow>();
  for (const r of rows) {
    if (r.status === "clarify" || (!r.lat && !r.lon)) continue;
    byKey.set(manualStopKey(r), r);
  }
  const picked: SortRow[] = [];
  for (const key of mapPicked.value) {
    const row = byKey.get(key);
    if (row) picked.push(row);
  }
  if (picked.length === 0 || picked.length !== byKey.size) {
    mapNotice.value = "Выберите на карте все адреса рейса по порядку";
    return;
  }
  const pickedSet = new Set<SortRow>(picked);
  const ordered = [...picked, ...rows.filter((r) => !pickedSet.has(r))];
  const ok = await reorderRunRows(mapRun.value, ordered);
  if (ok) {
    mapManual.value = false;
    mapPicked.value = [];
    mapNotice.value = "Порядок применён — маршрут пересчитан";
  }
}

const deliveredOrders = computed<AnyObj[]>(() => {
  const cid = selectedCourierId.value;
  if (!cid) return [];
  return props.orders
    .filter(
      (o) =>
        !o.deleted &&
        o.deliveryDate === props.activeDate &&
        o.status === "delivered" &&
        o.courierId === cid,
    )
    .sort(
      (a, b) =>
        (Number(a.deliveredAt) || 0) - (Number(b.deliveredAt) || 0) ||
        (Number(a.updatedAt) || 0) - (Number(b.updatedAt) || 0) ||
        (Number(a.routeSeq) || 0) - (Number(b.routeSeq) || 0),
    );
});
const deliveredBottles = computed(() =>
  deliveredOrders.value.reduce((n, o) => n + (Number(o.bottles) || 0), 0),
);
const lastDeliveredOrder = computed<AnyObj | null>(() =>
  deliveredOrders.value.length
    ? deliveredOrders.value[deliveredOrders.value.length - 1]
    : null,
);
const autoStartFromDelivered = ref(false);
function applyDeliveredStart() {
  const last = lastDeliveredOrder.value;
  if (last) {
    const addr = addressText(last).trim();
    if (addr) {
      form.start = addr;
      autoStartFromDelivered.value = true;
      return;
    }
  }
  if (autoStartFromDelivered.value) {
    form.start = props.places[0] || "";
    autoStartFromDelivered.value = false;
  }
}
watch(lastDeliveredOrder, (last) => {
  if (plannedRuns.value.length) return;
  if (last) {
    const addr = addressText(last).trim();
    if (
      addr &&
      (autoStartFromDelivered.value ||
        !form.start ||
        form.start === (props.places[0] || ""))
    ) {
      form.start = addr;
      autoStartFromDelivered.value = true;
    }
  } else if (autoStartFromDelivered.value) {
    form.start = props.places[0] || "";
    autoStartFromDelivered.value = false;
  }
});

function resetSelection() {
  plannedRuns.value = [];
  pendingClarify.value = [];
  applied.value = false;
  plannerError.value = "";
  plannerNotice.value = "";
  seenCandidateIds.clear();
  for (const o of candidateOrders.value) seenCandidateIds.add(o.id);
  selectedIds.value = candidateOrders.value.map((o) => o.id);
  applyDeliveredStart();
}
watch([() => props.activeDate, selectedCourierId], () => resetSelection(), {
  immediate: true,
});
watch(candidateOrders, (list) => {
  let changed = false;
  const next = selectedIds.value.slice();
  for (const o of list) {
    if (seenCandidateIds.has(o.id)) continue;
    seenCandidateIds.add(o.id);
    if (!next.includes(o.id)) {
      next.push(o.id);
      changed = true;
    }
  }
  if (changed) selectedIds.value = next;
});

function isSelected(id: string): boolean {
  return selectedIds.value.includes(id);
}
function toggleOrder(id: string) {
  if (usedIds.value.has(id)) return;
  selectedIds.value = isSelected(id)
    ? selectedIds.value.filter((x) => x !== id)
    : [...selectedIds.value, id];
  applied.value = false;
}
function selectAll() {
  selectedIds.value = candidateOrders.value.map((o) => o.id);
  applied.value = false;
}
function clearSelection() {
  selectedIds.value = selectedIds.value.filter((id) => usedIds.value.has(id));
  applied.value = false;
}

function onDateChange(e: Event) {
  const v = (e.target as HTMLInputElement).value;
  if (v) emit("update:activeDate", v);
}
function shiftDate(delta: number) {
  const [y, m, d] = props.activeDate.split("-").map(Number);
  if (!y || !m || !d) return;
  emit("update:activeDate", localIso(new Date(y, m - 1, d + delta)));
}

function orderToPlanOrder(o: AnyObj): PlanOrder {
  return {
    address: addressText(o).trim(),
    qty: Math.max(1, Number(o.bottles) || 1),
    number: o.id,
    index: 0,
    extra: false,
  };
}

async function syncRouteSortSettings() {
  const key = String(props.geoapifyKey || "").trim();
  const radius = Number(props.groupRadius) || 100;
  try {
    const st = await Rs.GetSettings();
    if (
      !st ||
      String(st.geoapifyKey || "").trim() !== key ||
      Number(st.groupRadius) !== radius
    ) {
      await Rs.SaveSettings({
        geoapifyKey: key,
        groupRadius: radius,
        returnToDepot: st?.returnToDepot ?? true,
        places: props.places || [],
      });
    }
  } catch {
    /* настройки RouteSort недоступны — работаем с текущими */
  }
}

async function buildRun() {
  if (building.value) return;
  plannerError.value = "";
  plannerNotice.value = "";
  if (!selectedCourierId.value) {
    plannerError.value = "Выберите курьера";
    return;
  }
  const todo = unplannedOrders.value;
  if (!todo.length) {
    plannerError.value = plannedRuns.value.length
      ? "Все отмеченные заказы уже распределены по рейсам"
      : "Отметьте заказы для маршрута";
    return;
  }
  if (!form.start.trim()) {
    plannerError.value = "Укажите начало рейса";
    return;
  }
  const load = Math.max(1, Math.round(Number(form.load) || 0));
  if (!Number.isFinite(load) || load <= 0) {
    plannerError.value = "Укажите загрузку рейса в бутылях";
    return;
  }
  const deliveredBefore =
    plannedRuns.value.length === 0 ? deliveredBottles.value : 0;
  const effectiveLoad = load - deliveredBefore;
  if (effectiveLoad <= 0) {
    plannerError.value = `В первом рейсе уже доставлено ${deliveredBefore} бут. — увеличьте загрузку рейса`;
    return;
  }
  building.value = true;
  pendingClarify.value = [];
  try {
    await syncRouteSortSettings();
    const req: PlanRequest = {
      orders: todo.map(orderToPlanOrder),
      start: form.start.trim(),
      end: form.end.trim() || form.start.trim(),
      load: effectiveLoad,
      city: form.city.trim() || props.city.trim(),
      overrides: null,
      groupRadius: Number(props.groupRadius) || 100,
    };
    const res = await Rs.PlanRun(req);
    const rows = res?.rows || [];
    if (!rows.length) {
      plannerError.value =
        res?.message ||
        "Не удалось построить рейс — проверьте адреса и загрузку";
      return;
    }
    const okRows = rows.filter((r) => r.status === "ok");
    if (!okRows.length) {
      pendingClarify.value = rows.filter((r) => r.status !== "ok");
      plannerError.value =
        res?.message ||
        "Адреса не распознаны точно — уточните их и соберите рейс снова";
      return;
    }
    const run: PlannedRun = {
      id: `run-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
      courierId: selectedCourierId.value,
      params: {
        start: form.start.trim(),
        end: form.end.trim() || form.start.trim(),
        load,
        city: form.city.trim() || props.city.trim(),
      },
      result: res,
    };
    plannedRuns.value.push(run);
    applied.value = false;
    const usedNow = new Set<string>();
    for (const r of plannedRuns.value) {
      for (const row of r.result.rows || []) usedNow.add(row.number);
    }
    const still = selectedOrders.value.filter((o) => !usedNow.has(o.id));
    if (still.length) {
      const prevStart = run.params.start;
      form.start = run.params.end;
      form.end = prevStart;
      autoStartFromDelivered.value = false;
      const leftBottles = still.reduce(
        (n, o) => n + (Number(o.bottles) || 0),
        0,
      );
      plannerNotice.value = `Рейс ${plannedRuns.value.length} готов. Осталось заказов: ${still.length} (${leftBottles} бут.)`;
    } else {
      plannerNotice.value = `Все отмеченные заказы распределены по рейсам (${plannedRuns.value.length})`;
    }
  } catch (e: any) {
    plannerError.value = "Ошибка: " + (e?.message || String(e));
  } finally {
    building.value = false;
  }
}

function removeRun(index: number) {
  plannedRuns.value.splice(index, 1);
  applied.value = false;
  plannerNotice.value = "";
}

function okRows(run: PlannedRun): SortRow[] {
  return (run.result.rows || []).filter((r) => r.status === "ok");
}
function okCount(run: PlannedRun): number {
  return okRows(run).length;
}
function okIndex(run: PlannedRun, rowIndex: number): number {
  const rows = run.result.rows || [];
  let n = 0;
  for (let i = 0; i <= rowIndex && i < rows.length; i++) {
    if (rows[i].status === "ok") n++;
  }
  return n;
}

async function reorderRunRows(
  runIndex: number,
  rows: SortRow[],
): Promise<boolean> {
  const run = plannedRuns.value[runIndex];
  if (!run || reordering.value !== null) return false;
  reordering.value = runIndex;
  plannerError.value = "";
  try {
    const res = await Rs.ReorderRun({
      rows,
      start: run.params.start,
      end: run.params.end,
      city: run.params.city,
      overrides: null,
      groupRadius: Number(props.groupRadius) || 100,
    });
    if (!(res.rows || []).length) {
      plannerError.value = res.message || "Не удалось пересчитать маршрут";
      return false;
    }
    run.result = res;
    applied.value = false;
    plannerNotice.value = res.message || "";
    return true;
  } catch (e: any) {
    plannerError.value = "Ошибка: " + (e?.message || String(e));
    return false;
  } finally {
    reordering.value = null;
  }
}

async function moveStop(runIndex: number, rowIndex: number, delta: number) {
  const run = plannedRuns.value[runIndex];
  if (!run || reordering.value !== null) return;
  const rows = [...(run.result.rows || [])];
  const okIdx = rows
    .map((r, i) => (r.status === "ok" ? i : -1))
    .filter((i) => i >= 0);
  const pos = okIdx.indexOf(rowIndex);
  const target = pos + delta;
  if (pos < 0 || target < 0 || target >= okIdx.length) return;
  const a = okIdx[pos];
  const b = okIdx[target];
  [rows[a], rows[b]] = [rows[b], rows[a]];
  await reorderRunRows(runIndex, rows);
}

async function applyPlan() {
  if (applying.value || !plannedRuns.value.length) return;
  const seqByCourier = new Map<string, number>();
  const seen = new Set<string>();
  const updates: AnyObj[] = [];
  for (const run of plannedRuns.value) {
    const cid = run.courierId || selectedCourierId.value;
    for (const row of run.result.rows || []) {
      if (row.status !== "ok" || seen.has(row.number)) continue;
      seen.add(row.number);
      const o = props.orders.find((x) => x.id === row.number);
      if (!o) continue;
      const seq = (seqByCourier.get(cid) || 0) + 1;
      seqByCourier.set(cid, seq);
      updates.push({
        ...o,
        courierId: cid,
        routeSeq: seq,
        status: o.status === "new" ? "assigned" : o.status,
      });
    }
  }
  if (!updates.length) {
    plannerError.value = "В рейсах нет распознанных заказов для применения";
    return;
  }
  applying.value = true;
  plannerError.value = "";
  try {
    await props.saveOrders(
      updates,
      `Маршрут применён: ${updates.length} заказов, рейсов ${plannedRuns.value.length}`,
    );
    applied.value = true;
    plannerNotice.value =
      "Порядок применён к заказам — курьер увидит маршрут в своём приложении";
  } catch (e: any) {
    plannerError.value = "Ошибка: " + (e?.message || String(e));
  } finally {
    applying.value = false;
  }
}

// ---------- уточнение адреса ----------
const clarifyRow = ref<SortRow | null>(null);
const clarifyRunIndex = ref<number | null>(null);
const clarifyInput = ref("");
const clarifySugs = ref<Point[]>([]);
const clarifyLoading = ref(false);
const clarifySaving = ref(false);
const clarifyError = ref("");

function openClarify(row: SortRow, runIndex: number | null) {
  clarifyRow.value = row;
  clarifyRunIndex.value = runIndex;
  const order = props.orders.find((o) => o.id === row.number);
  clarifyInput.value =
    String(order?.addressText || "").trim() || row.address || "";
  clarifySugs.value = [];
  clarifyError.value = "";
  void searchClarify();
}
function closeClarify() {
  clarifyRow.value = null;
  clarifyRunIndex.value = null;
  clarifySugs.value = [];
  clarifyError.value = "";
}
async function searchClarify() {
  const text = clarifyInput.value.trim();
  if (text.length < 2) return;
  const city = form.city.trim() || props.city.trim();
  clarifyLoading.value = true;
  clarifyError.value = "";
  try {
    const fast = await Rs.SuggestFast(text, city).catch(() => []);
    if (fast?.length) clarifySugs.value = fast.filter((p) => p.label);
    const full = await Rs.Suggest(text, city).catch(() => []);
    if (full?.length) {
      const seen = new Set<string>();
      const merged: Point[] = [];
      for (const p of [...full, ...clarifySugs.value]) {
        if (!p.label || seen.has(p.label)) continue;
        seen.add(p.label);
        merged.push(p);
      }
      clarifySugs.value = merged;
    }
  } catch {
    /* ignore */
  } finally {
    clarifyLoading.value = false;
  }
}
async function saveClarify() {
  const row = clarifyRow.value;
  if (!row || clarifySaving.value) return;
  const corrected = clarifyInput.value.trim();
  if (!corrected) {
    clarifyError.value = "Укажите адрес";
    return;
  }
  const order = props.orders.find((o) => o.id === row.number);
  if (!order) {
    clarifyError.value = "Заказ не найден";
    return;
  }
  clarifySaving.value = true;
  clarifyError.value = "";
  try {
    if (corrected !== row.address) {
      await Rs.SaveSynonym(row.address, corrected).catch(() => undefined);
    }
    await props.saveOrders(
      [{ ...order, addressText: corrected }],
      `Адрес уточнён: ${corrected}`,
    );
    if (clarifyRunIndex.value !== null) {
      const run = plannedRuns.value[clarifyRunIndex.value];
      if (run) {
        run.result.rows = (run.result.rows || []).filter(
          (r) => !(r.number === row.number && r.status !== "ok"),
        );
      }
    } else {
      pendingClarify.value = pendingClarify.value.filter(
        (r) => r.number !== row.number,
      );
    }
    applied.value = false;
    plannerNotice.value = `Адрес уточнён — заказ «${corrected}» можно включить в следующий рейс`;
    closeClarify();
  } catch (e: any) {
    clarifyError.value = "Ошибка: " + (e?.message || String(e));
  } finally {
    clarifySaving.value = false;
  }
}

onMounted(() => {
  if (!selectedCourierId.value && props.couriers.length)
    selectedCourierId.value = props.couriers[0].id;
});
</script>

<style scoped>
.planner {
  display: flex;
  flex-direction: column;
  flex: 1;
  min-height: 0;
  min-width: 0;
  padding: 18px 24px 18px;
  overflow: hidden;
}
.planner-head {
  display: flex;
  align-items: flex-end;
  justify-content: space-between;
  gap: 16px;
  flex-wrap: wrap;
  margin-bottom: 12px;
}
.planner-head h2 {
  margin: 0;
  font-size: 20px;
  font-weight: 700;
  letter-spacing: -0.02em;
}
.planner-sub {
  margin: 4px 0 0;
  font-size: 12.5px;
  color: var(--muted);
}
.planner-datebar {
  display: flex;
  align-items: center;
  gap: 6px;
}
.planner-date {
  width: 150px;
}
.planner-cols {
  display: flex;
  gap: 14px;
  flex: 1;
  min-height: 0;
}
.planner-left {
  width: 390px;
  flex: 0 0 390px;
  min-height: 0;
  overflow: hidden;
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding-right: 2px;
}
.planner-card {
  padding: 12px 14px;
  flex: 0 0 auto;
}
.planner-orders-card {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  flex-direction: column;
}
.planner-route-card {
  flex: 0 0 auto;
  padding: 10px 14px 11px;
  overflow-y: auto;
}
.planner-split {
  height: 10px;
  flex: 0 0 10px;
  margin: -5px 0;
  display: flex;
  align-items: center;
  justify-content: center;
  cursor: ns-resize;
  touch-action: none;
}
.planner-split::before {
  content: "";
  width: 46px;
  height: 4px;
  border-radius: 999px;
  background: var(--line-strong, var(--line));
  transition: background 0.15s;
}
.planner-split:hover::before,
.planner-split.dragging::before {
  background: var(--accent);
}
.planner-route-card .planner-card-head {
  margin-bottom: 6px;
}
.planner-compact-row {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-bottom: 5px;
}
.planner-compact-row > label {
  width: 64px;
  flex: 0 0 64px;
  margin: 0;
  font-size: 11.5px;
  color: var(--muted);
}
.planner-compact-row .inp {
  height: 32px;
  min-height: 32px;
  padding: 0 8px;
  font-size: 12.5px;
}
.planner-eq-btn {
  padding: 0 8px;
  height: 32px;
  min-height: 32px;
  flex: 0 0 auto;
}
.planner-load-inp {
  width: 58px;
  flex: 0 0 58px;
  text-align: center;
}
.planner-inline-label {
  width: auto !important;
  flex: 0 0 auto !important;
  margin-left: 4px !important;
}
.planner-city-inp {
  flex: 1;
  min-width: 0;
}
.planner-build-btn {
  min-height: 36px;
  margin-top: 2px;
}
.planner-card-head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 8px;
}
.planner-card-head h3 {
  margin: 0;
  font-size: 14px;
  font-weight: 700;
}
.planner-card-head .muted {
  font-size: 11.5px;
}
.planner-order-tools {
  display: flex;
  gap: 6px;
  align-items: center;
  margin: 8px 0 6px;
}
.planner-order-tools .inp {
  flex: 1;
  min-width: 0;
  height: 34px;
}
.planner-orders {
  flex: 1;
  min-height: 0;
  max-height: none;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 4px;
  margin-top: 4px;
}
.planner-order {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 7px 8px;
  border: 1px solid var(--line);
  border-radius: 10px;
  background: var(--surface);
  cursor: pointer;
}
.planner-order.checked {
  border-color: var(--accent-line, var(--accent));
  background: var(--accent-soft);
}
.planner-order.planned {
  opacity: 0.68;
  cursor: default;
}
.planner-order-main {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 1px;
}
.planner-order-main b {
  font-size: 13px;
  font-weight: 600;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.planner-order-main small {
  font-size: 11.5px;
  color: var(--muted);
}
.planner-hint {
  font-size: 11.5px;
  color: var(--muted);
  margin-bottom: 6px;
}
.planner-notice {
  margin-top: 8px;
  font-size: 12px;
  color: var(--ok, var(--accent));
}
.planner-right {
  flex: 1;
  min-width: 0;
  min-height: 0;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.planner-empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  text-align: center;
  color: var(--muted);
  padding: 46px 28px;
  border-style: dashed;
  flex: 1;
}
.planner-empty b {
  color: var(--ink);
  font-size: 15px;
}
.planner-empty span {
  max-width: 520px;
  font-size: 13px;
  line-height: 1.5;
}
.planner-toolbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  flex-wrap: wrap;
  padding: 10px 12px;
  flex: 0 0 auto;
}
.planner-total {
  font-size: 12.5px;
  color: var(--ink-2);
}
.planner-runs {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.planner-run {
  padding: 12px 14px;
}
.planner-run-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  margin-bottom: 8px;
}
.planner-run-head > div:first-child {
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.planner-run-head .muted {
  font-size: 12px;
}
.planner-run-msg {
  font-size: 12px;
  color: var(--warn, var(--muted));
  margin-bottom: 6px;
}
.planner-delivered {
  margin-bottom: 8px;
  padding: 7px 9px;
  border: 1px solid var(--line);
  border-radius: 10px;
  background: var(--surface-2);
}
.planner-delivered summary {
  cursor: pointer;
  font-size: 12px;
  font-weight: 600;
  color: var(--ink-2);
}
.planner-delivered-list {
  margin-top: 6px;
  display: flex;
  flex-direction: column;
  gap: 4px;
  max-height: 180px;
  overflow-y: auto;
}
.planner-stop-done {
  background: transparent;
  opacity: 0.85;
}
.planner-stop-no.done {
  background: var(--ok, var(--accent));
}
.planner-stops {
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.planner-stop {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 8px;
  border: 1px solid var(--line);
  border-radius: 9px;
  background: var(--surface);
}
.planner-stop-no {
  width: 26px;
  height: 26px;
  flex: 0 0 26px;
  border-radius: 50%;
  background: var(--accent);
  color: #fff;
  display: grid;
  place-items: center;
  font-size: 12px;
  font-weight: 700;
}
.planner-stop-body {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 1px;
}
.planner-stop-body b {
  font-size: 13px;
  font-weight: 600;
}
.planner-stop-body small {
  font-size: 11.5px;
  color: var(--muted);
}
.planner-leg {
  font-size: 11.5px;
  white-space: nowrap;
}
.planner-stop-actions {
  display: flex;
  gap: 2px;
}
.planner-stop-actions .btn {
  padding: 0 6px;
  min-height: 26px;
  height: 26px;
}
.planner-clarify {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 7px 9px;
  border: 1px solid var(--warn, #d18b12);
  border-radius: 9px;
  background: var(--warn-soft, var(--surface-2));
  font-size: 12px;
  color: var(--ink-2);
}
.planner-map-modal {
  width: 98vw;
  max-width: 1900px;
  height: 94vh;
  max-height: 94vh;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}
.planner-map-controls {
  flex: 0 0 auto;
  margin-top: 8px;
  padding: 8px 10px;
  border: 1px solid var(--line);
  border-radius: 10px;
  background: var(--surface-2);
}
.planner-map-row {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.planner-map-run {
  display: flex;
  align-items: center;
  gap: 6px;
}
.planner-map-run label {
  margin: 0;
  font-size: 12px;
  color: var(--muted);
}
.planner-map-run .inp {
  width: auto;
  min-width: 110px;
  height: 32px;
}
.planner-map-hint {
  margin: 6px 0 0;
  font-size: 12px;
  color: var(--muted);
}
.planner-map-notice {
  margin: 4px 0 0;
  font-size: 12px;
  color: var(--accent);
}
.planner-map-wrap {
  flex: 1;
  min-height: 0;
  margin-top: 8px;
  border-radius: 12px;
  overflow: hidden;
  background: #0d1117;
}
.planner-suggest {
  margin-top: 8px;
  display: flex;
  flex-direction: column;
  gap: 4px;
  max-height: 220px;
  overflow-y: auto;
}
.planner-suggest-item {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 1px;
  text-align: left;
  padding: 7px 9px;
  border: 1px solid var(--line);
  border-radius: 9px;
  background: var(--surface);
  color: var(--ink);
  cursor: pointer;
}
.planner-suggest-item:hover {
  border-color: var(--accent);
  background: var(--accent-soft);
}
.planner-suggest-item small {
  font-size: 11px;
  color: var(--muted);
}
</style>
