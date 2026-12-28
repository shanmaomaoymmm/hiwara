import { defineStore } from 'pinia';
import { getOfficialTagSuggestions, type OfficialTag } from './api/tags';

let searchToken = 0;

export const officialTagsStore = defineStore('officialTags', {
  state: () => ({
    query: '',
    results: [] as OfficialTag[],
    searching: false,
    error: null as string | null,
  }),
  actions: {
    async search(rawQuery: string, isAI = false) {
      const query = rawQuery.trim().toLowerCase().replace(/\s+/g, '_');
      const token = ++searchToken;
      this.query = query;
      this.error = null;
      if (!query) {
        this.results = [];
        this.searching = false;
        return;
      }

      this.searching = true;
      this.results = [];
      try {
        const data = await getOfficialTagSuggestions(query, isAI);
        if (token !== searchToken) return;
        this.results = data.results;
      } catch (error) {
        if (token !== searchToken) return;
        this.error = error instanceof Error ? error.message : String(error);
        this.results = [];
      } finally {
        if (token === searchToken) this.searching = false;
      }
    },
    clearSearch() {
      searchToken++;
      this.query = '';
      this.results = [];
      this.searching = false;
      this.error = null;
    },
  },
});
