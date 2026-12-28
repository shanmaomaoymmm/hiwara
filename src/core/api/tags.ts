import { API_URL } from './config';
import { getSendRequestIwara } from './iwara';

export interface OfficialTag {
  id: string;
  type: string;
  sensitive: boolean;
}

export interface OfficialTagSuggestions {
  count: number;
  limit: number;
  page: number;
  results: OfficialTag[];
}

export async function getOfficialTagSuggestions(query: string, isAI = false): Promise<OfficialTagSuggestions> {
  const response = await getSendRequestIwara(`${API_URL}/autocomplete/tags`, isAI, undefined, { query });
  const data = response?.data as OfficialTagSuggestions | undefined;
  if (!data || !Array.isArray(data.results)) throw new Error('Invalid official tag suggestions');
  return data;
}
