<script setup lang="ts">
import { toasts, dismissToast } from "../lib/toast";
</script>

<template>
  <div class="toasts">
    <div v-for="t in toasts" :key="t.id" class="toast">
      <span class="toast-msg">{{ t.message }}</span>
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
  align-items: center;
  gap: 10px;
  padding: 10px 12px;
  background: #fdecea;
  border: 1px solid #f3b4ae;
  border-radius: 6px;
  color: #8a1c11;
  font-size: 13px;
  box-shadow: 0 2px 8px rgba(0, 0, 0, 0.15);
}

.toast-msg {
  flex: 1;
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
