// Perfiles de dispositivo para k6/browser.
//
// Los tamaños y user agents siguen los descriptores de playwright.devices.
// La idea de variar personas/dispositivos viene de mobile-agent-testers (MIT):
// https://github.com/pierridotite/mobile-agent-testers
//
// Claves para DEVICES=... (k6). En mac-probar se usan los nombres de Playwright
// (iPhone_13, Pixel_7, iPad_(gen_7), Desktop_Chrome, ...).

const iphoneSafari = (ios) =>
  `Mozilla/5.0 (iPhone; CPU iPhone OS ${ios} like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/${ios.split('_')[0]}.0 Mobile/15E148 Safari/604.1`;

const ipadSafari = (ios) =>
  `Mozilla/5.0 (iPad; CPU OS ${ios} like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/${ios.split('_')[0]}.0 Mobile/15E148 Safari/604.1`;

const chromeAndroid = (model, version = '116.0.0.0') =>
  `Mozilla/5.0 (Linux; Android 13; ${model}) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/${version} Mobile Safari/537.36`;

const chromeDesktop =
  'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36';

export const devices = {
  iPhone_13: {
    label: 'iPhone 13 · Safari',
    context: {
      viewport: { width: 390, height: 844 },
      deviceScaleFactor: 3,
      isMobile: true,
      hasTouch: true,
      locale: 'es-VE',
      timezoneId: 'America/Caracas',
      colorScheme: 'light',
      userAgent: iphoneSafari('15_0'),
    },
  },
  iPhone_SE: {
    label: 'iPhone SE · Safari',
    context: {
      viewport: { width: 375, height: 667 },
      deviceScaleFactor: 2,
      isMobile: true,
      hasTouch: true,
      locale: 'es-VE',
      timezoneId: 'America/Caracas',
      colorScheme: 'light',
      userAgent: iphoneSafari('15_0'),
    },
  },
  Pixel_7: {
    label: 'Pixel 7 · Chrome · dark',
    context: {
      viewport: { width: 412, height: 915 },
      deviceScaleFactor: 2.625,
      isMobile: true,
      hasTouch: true,
      locale: 'es-VE',
      timezoneId: 'America/Caracas',
      colorScheme: 'dark',
      userAgent: chromeAndroid('Pixel 7'),
    },
  },
  Pixel_5: {
    label: 'Pixel 5 · Chrome',
    context: {
      viewport: { width: 393, height: 851 },
      deviceScaleFactor: 2.75,
      isMobile: true,
      hasTouch: true,
      locale: 'es-VE',
      timezoneId: 'America/Caracas',
      colorScheme: 'light',
      userAgent: chromeAndroid('Pixel 5'),
    },
  },
  Galaxy_S9_plus: {
    label: 'Galaxy S9+ · Chrome',
    context: {
      viewport: { width: 320, height: 658 },
      deviceScaleFactor: 4.5,
      isMobile: true,
      hasTouch: true,
      locale: 'es-VE',
      timezoneId: 'America/Caracas',
      colorScheme: 'light',
      userAgent: chromeAndroid('SM-G965F', '116.0.0.0'),
    },
  },
  Pixel_Tablet: {
    label: 'Pixel Tablet · Chrome',
    context: {
      viewport: { width: 1280, height: 800 },
      deviceScaleFactor: 2,
      isMobile: false,
      hasTouch: true,
      locale: 'es-VE',
      timezoneId: 'America/Caracas',
      colorScheme: 'light',
      userAgent: chromeAndroid('Pixel Tablet'),
    },
  },
  iPad_gen_7: {
    label: 'iPad (gen 7) · Safari',
    context: {
      viewport: { width: 810, height: 1080 },
      deviceScaleFactor: 2,
      isMobile: true,
      hasTouch: true,
      locale: 'es-VE',
      timezoneId: 'America/Caracas',
      colorScheme: 'light',
      userAgent: ipadSafari('15_0'),
    },
  },
  iPad_Pro_11: {
    label: 'iPad Pro 11 · Safari',
    context: {
      viewport: { width: 834, height: 1194 },
      deviceScaleFactor: 2,
      isMobile: true,
      hasTouch: true,
      locale: 'es-VE',
      timezoneId: 'America/Caracas',
      colorScheme: 'light',
      userAgent: ipadSafari('15_0'),
    },
  },
  Desktop_Chrome: {
    label: 'Desktop · Chrome',
    context: {
      viewport: { width: 1280, height: 900 },
      deviceScaleFactor: 1,
      isMobile: false,
      hasTouch: false,
      locale: 'es-VE',
      timezoneId: 'America/Caracas',
      colorScheme: 'light',
      userAgent: chromeDesktop,
    },
  },
};
