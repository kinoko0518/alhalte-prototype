import { createBanquetteApi } from './banquette';
import { createCellarApi } from './cellar';
import { AlhalteApiError, type AlhalteApiOptions, AlhalteHttpClient } from './client';
import { createMaitreDApi } from './maitreD';

export { AlhalteApiError, type AlhalteApiOptions, AlhalteHttpClient } from './client';
export { createMaitreDApi } from './maitreD';
export { createCellarApi } from './cellar';
export { createBanquetteApi } from './banquette';

type MaitreDApi = ReturnType<typeof createMaitreDApi>;
type CellarApi = ReturnType<typeof createCellarApi>;
type BanquetteApi = ReturnType<typeof createBanquetteApi>;

export interface AlhalteApi extends MaitreDApi, CellarApi, BanquetteApi {}

/**
 * Typed HTTP + SSE client for Alhalte v2 Restaurant endpoints
 * (`maitre-d`, `cellar`, `banquette`).
 */
export class AlhalteApi {
  readonly baseUrl: string;

  constructor(baseUrlOrOptions: string | AlhalteApiOptions = '') {
    const client = new AlhalteHttpClient(baseUrlOrOptions);
    this.baseUrl = client.baseUrl;
    Object.assign(
      this,
      createMaitreDApi(client),
      createCellarApi(client),
      createBanquetteApi(client),
    );
  }
}
