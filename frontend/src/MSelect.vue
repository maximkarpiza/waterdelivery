<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";

type Option = { value: string; label: string };

const props = withDefaults(
  defineProps<{
    modelValue: string | number | null | undefined;
    options: Option[];
    placeholder?: string;
    variant?: "input" | "filter";
    disabled?: boolean;
    ariaLabel?: string;
  }>(),
  { placeholder: "—", variant: "input", disabled: false, ariaLabel: "" },
);
const emit = defineEmits<{
  (e: "update:modelValue", value: string): void;
  (e: "change", value: string): void;
}>();

const rootEl = ref<HTMLElement | null>(null);
const toggleEl = ref<HTMLButtonElement | null>(null);
const menuEl = ref<HTMLElement | null>(null);
const open = ref(false);
const menuStyle = ref<Record<string, string>>({});

const current = computed(() => String(props.modelValue ?? ""));
const selected = computed(
  () => props.options.find((o) => String(o.value) === current.value) || null,
);
const display = computed(() =>
  selected.value ? selected.value.label : props.placeholder,
);

function positionMenu() {
  const el = toggleEl.value;
  if (!el) return;
  const r = el.getBoundingClientRect();
  const width = Math.max(r.width, 160);
  const maxH = Math.min(280, Math.round(window.innerHeight * 0.5));
  const spaceBelow = window.innerHeight - r.bottom - 8;
  const top =
    spaceBelow >= Math.min(maxH, 160)
      ? r.bottom + 4
      : Math.max(8, r.top - maxH - 4);
  const left = Math.max(8, Math.min(r.left, window.innerWidth - width - 8));
  menuStyle.value = {
    position: "fixed",
    left: `${left}px`,
    top: `${top}px`,
    width: `${width}px`,
    maxHeight: `${maxH}px`,
    zIndex: "200",
  };
}

function toggle() {
  if (props.disabled) return;
  if (open.value) {
    open.value = false;
    return;
  }
  open.value = true;
  positionMenu();
}

function choose(value: string) {
  open.value = false;
  if (String(value) !== current.value) {
    emit("update:modelValue", value);
    emit("change", value);
  }
}

function onDocPointer(e: Event) {
  if (!open.value) return;
  const target = e.target as Node | null;
  if (
    target &&
    (rootEl.value?.contains(target) || menuEl.value?.contains(target))
  ) {
    return;
  }
  open.value = false;
}

function onDocKey(e: KeyboardEvent) {
  if (e.key === "Escape") open.value = false;
}

function onAnyScroll(e: Event) {
  if (!open.value) return;
  const target = e.target as Node | null;
  if (target && menuEl.value?.contains(target)) return;
  open.value = false;
}

function onResize() {
  if (open.value) positionMenu();
}

onMounted(() => {
  document.addEventListener("pointerdown", onDocPointer, true);
  document.addEventListener("keydown", onDocKey);
  document.addEventListener("scroll", onAnyScroll, true);
  window.addEventListener("resize", onResize);
});
onBeforeUnmount(() => {
  document.removeEventListener("pointerdown", onDocPointer, true);
  document.removeEventListener("keydown", onDocKey);
  document.removeEventListener("scroll", onAnyScroll, true);
  window.removeEventListener("resize", onResize);
});
</script>

<template>
  <div
    ref="rootEl"
    class="m-dd"
    :class="[`m-dd-${variant}`, { open, disabled }]"
  >
    <button
      ref="toggleEl"
      type="button"
      class="m-dd-toggle"
      :disabled="disabled"
      :aria-label="ariaLabel || undefined"
      :aria-expanded="open"
      @click="toggle"
    >
      <span class="m-dd-value">{{ display }}</span>
      <svg
        class="m-dd-caret"
        width="12"
        height="8"
        viewBox="0 0 12 8"
        fill="none"
        aria-hidden="true"
      >
        <path
          d="M1 1.5 6 6.5l5-5"
          stroke="currentColor"
          stroke-width="1.8"
          stroke-linecap="round"
          stroke-linejoin="round"
        />
      </svg>
    </button>
    <Teleport to="body">
      <div
        v-if="open"
        ref="menuEl"
        class="m-dd-menu"
        role="listbox"
        :style="menuStyle"
      >
        <button
          v-for="opt in options"
          :key="opt.value"
          type="button"
          class="m-dd-option"
          :class="{ on: String(opt.value) === current }"
          role="option"
          :aria-selected="String(opt.value) === current"
          @click="choose(String(opt.value))"
        >
          <span>{{ opt.label }}</span>
          <svg
            v-if="String(opt.value) === current"
            width="14"
            height="14"
            viewBox="0 0 24 24"
            fill="none"
            aria-hidden="true"
          >
            <path
              d="m5 12.5 4.5 4.5L19 7.5"
              stroke="currentColor"
              stroke-width="2.2"
              stroke-linecap="round"
              stroke-linejoin="round"
            />
          </svg>
        </button>
      </div>
    </Teleport>
  </div>
</template>
