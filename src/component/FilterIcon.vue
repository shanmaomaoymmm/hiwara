<script setup lang="ts">
defineProps<{ count?: number }>()
</script>

<template>
  <span class="filter-icon">
    <font-awesome-icon icon="fa-solid fa-filter" />
    <span v-if="count && count > 0" class="filter-badge">{{ count }}</span>
  </span>
</template>

<style lang="scss" scoped>
.filter-icon {
  position: relative;
  display: inline-flex;
  align-items: center;
  justify-content: center;
}

.filter-badge {
  position: absolute;
  top: -7px;
  right: -9px;
  min-width: 16px;
  height: 16px;
  padding: 0 4px;
  border-radius: 999px;
  background-color: var(--color-primary);
  color: #fff;
  font-size: 10px;
  line-height: 16px;
  text-align: center;
  box-sizing: border-box;
  pointer-events: none;
}
</style>
