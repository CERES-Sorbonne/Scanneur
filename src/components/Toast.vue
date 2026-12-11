<script setup lang="ts">
import { toasts, dismissToast } from "../lib/toast";
</script>

<template>
  <div class="toasts">
    <div v-for="t in toasts" :key="t.id" class="toast" :class="t.level">
      <div class="toast-msg">
        <strong>{{ t.kind }}</strong>
        <span v-if="t.files.length">
          ({{ t.files.length }} fichier{{ t.files.length > 1 ? "s" : "" }}) :
          {{ t.files.slice(0, 3).join(", ") }}<template v-if="t.files.length > 3">, ...</template>
        </span>
        <div v-if="t.reason" class="toast-reason" :title="t.reason">{{ t.reason }}</div>
      </div>
      <button class="toast-close" @click="dismissToast(t.id)" title="Fermer">
        &times;
      </button>
    </div>
  </div>
</template>

<style scoped>
.toasts {
  position: fixed;
  bottom: 16px;
  right: 16px;
  display: flex;
  flex-direction: column;
  gap: 8px;
  z-index: 1000;
  max-width: 360px;
}

.toast {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  padding: 10px 12px;
  background: #fdecea;
  border: 1px solid #f3b4ae;
  border-radius: 6px;
  color: #8a1c11;
  font-size: 13px;
  box-shadow: 0 2px 8px rgba(0, 0, 0, 0.15);
}

.toast.success {
  background: #e8f5e9;
  border-color: #a5d6a7;
  color: #1b5e20;
}

.toast-msg {
  flex: 1;
  min-width: 0;
}

.toast-reason {
  margin-top: 2px;
  font-size: 12px;
  opacity: 0.8;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.toast-close {
  border: none;
  background: transparent;
  color: inherit;
  font-size: 18px;
  line-height: 1;
  cursor: pointer;
  padding: 0 2px;
}
</style>
