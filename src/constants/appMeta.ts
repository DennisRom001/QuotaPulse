// Centralized app metadata used by the UI.
export const APP_NAME = 'LumeQuota';
/**
 * Provider messages written by the backend still carry the app's former name
 * (the provider modules are kept as they are); show the current one.
 */
export const withAppName = (text: string) => text.replace(/QuotaPulse/g, APP_NAME);
// Build-time fallback only (package.json, injected by Vite). The running app
// shows the real installed version through `useAppVersion()`, which asks the
// Tauri runtime; never type a version here by hand.
export const APP_VERSION = __APP_VERSION__;
export const APP_AUTHOR = 'Dennis Romero';
// Public repository URL (the About panel shows a "GitHub Repo" button for it;
// set it to '' to hide the button).
export const APP_REPO_URL = 'https://github.com/DennisRom001/QuotaPulse';
