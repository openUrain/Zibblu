const agent = navigator.userAgent;
export const ipad = /iPad/.test(agent) || (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
export const ios = ipad || /iPhone|iPod/.test(agent);
export const android = /Android/.test(agent);
export const mobile = ios || android;
export const windows = /Windows/.test(agent);
export const linux = !android && /Linux/.test(agent);
export const desktop = windows || linux;
export const fullClient = desktop || android;
