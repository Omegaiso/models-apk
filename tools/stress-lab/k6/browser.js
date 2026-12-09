// Navegador real (Chromium) por dispositivo: portada/rutas, scroll horizontal
// y captura de pantalla. El informe visual detallado (consola, peticiones
// fallidas, overflow) lo genera la skill pruebas-en-mac con Playwright.
import { browser } from 'k6/browser';
import { check } from 'k6';
import { devices } from './devices.js';

const BASE = __ENV.BASE_URL || 'http://127.0.0.1:3190';
const REPORT_DIR = __ENV.REPORT_DIR || 'reports/browser';
const DEVICES = (__ENV.DEVICES || 'iPhone_13,Pixel_7,iPad_gen_7,Desktop_Chrome')
  .split(',')
  .map((d) => d.trim())
  .filter(Boolean);
const PATHS = (__ENV.PATHS || '/')
  .split(',')
  .map((p) => p.trim())
  .filter(Boolean);

export const options = {
  scenarios: {
    ui: {
      executor: 'shared-iterations',
      vus: 1,
      iterations: DEVICES.length * PATHS.length,
      options: {
        browser: { type: 'chromium' },
      },
    },
  },
  thresholds: {
    checks: ['rate>0.95'],
  },
};

export default async function () {
  const deviceKey = DEVICES[__ITER % DEVICES.length];
  const path = PATHS[Math.floor(__ITER / DEVICES.length) % PATHS.length];
  const device = devices[deviceKey];
  if (!device) {
    throw new Error(`Dispositivo desconocido: ${deviceKey}`);
  }

  const context = await browser.newContext(device.context);
  const page = await context.newPage();
  try {
    const response = await page.goto(`${BASE}${path}`, { waitUntil: 'networkidle' });
    check(response, {
      [`${deviceKey} ${path} status < 400`]: (r) => r.status() < 400,
    });

    const layout = await page.evaluate(() => ({
      scrollWidth: document.documentElement.scrollWidth,
      innerWidth: window.innerWidth,
    }));
    check(layout, {
      [`${deviceKey} ${path} sin scroll horizontal`]: (l) =>
        l.scrollWidth <= l.innerWidth + 1,
    });

    const file = `${REPORT_DIR}/${deviceKey}${path.replace(/\//g, '_')}.png`;
    await page.screenshot({ path: file, fullPage: true });
  } finally {
    await page.close();
    await context.close();
  }
}
