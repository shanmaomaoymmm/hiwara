import { defineStore } from 'pinia';
import {
  getFilterPresets,
  saveFilterPreset,
  renameFilterPreset,
  deleteFilterPreset,
  type FilterPreset,
} from './database';

export const filterPresetStore = defineStore('filterPresets', {
  state: () => ({
    presets: [] as FilterPreset[],
    loaded: false,
  }),
  actions: {
    async load(force = false) {
      if (this.loaded && !force) return;
      this.presets = await getFilterPresets();
      this.loaded = true;
    },
    async save(name: string, include: string[], exclude: string[], date: string | null = null, overwrite = false) {
      await saveFilterPreset(name, include, exclude, date, overwrite);
      this.presets = await getFilterPresets();
      this.loaded = true;
    },
    async rename(id: number, name: string) {
      await renameFilterPreset(id, name);
      this.presets = await getFilterPresets();
      this.loaded = true;
    },
    async remove(id: number) {
      await deleteFilterPreset(id);
      this.presets = this.presets.filter((preset) => preset.id !== id);
    },
  },
});
