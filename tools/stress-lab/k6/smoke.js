// Smoke test mínimo: una petición a la portada y comprobaciones básicas.
import http from 'k6/http';
import { check } from 'k6';

const BASE = __ENV.BASE_URL || 'http://127.0.0.1:3190';

export const options = {
  vus: 1,
  iterations: 1,
  thresholds: {
    http_req_failed: ['rate==0'],
    checks: ['rate==1'],
  },
};

export default function () {
  const res = http.get(`${BASE}/`);
  check(res, {
    'status < 400': (r) => r.status < 400,
    'respuesta HTML': (r) => typeof r.body === 'string' && r.body.includes('<html'),
  });
}
