// Carga HTTP: varias rutas por iteración, con rampa, meseta y bajada.
import http from 'k6/http';
import { check, sleep } from 'k6';

const BASE = __ENV.BASE_URL || 'http://127.0.0.1:3190';
const PATHS = (__ENV.PATHS || '/')
  .split(',')
  .map((p) => p.trim())
  .filter(Boolean);
const VUS = Number(__ENV.VUS || 10);

export const options = {
  stages: [
    { duration: __ENV.RAMP || '30s', target: VUS },
    { duration: __ENV.HOLD || '1m', target: VUS },
    { duration: __ENV.DOWN || '20s', target: 0 },
  ],
  thresholds: {
    http_req_failed: ['rate<0.02'],
    http_req_duration: ['p(95)<1500'],
    checks: ['rate>0.98'],
  },
};

export default function () {
  const responses = http.batch(
    PATHS.map((path) => ({
      method: 'GET',
      url: `${BASE}${path}`,
      tags: { path },
    })),
  );

  responses.forEach((res, i) => {
    check(res, {
      [`${PATHS[i]} status < 400`]: (r) => r.status < 400,
      [`${PATHS[i]} body`]: (r) => typeof r.body === 'string' && r.body.length > 100,
    });
  });

  sleep(Number(__ENV.SLEEP || 1));
}
