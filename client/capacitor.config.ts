import type { CapacitorConfig } from "@capacitor/cli";

const config: CapacitorConfig = {
  appId: "com.linuxplay.client",
  appName: "Linux Play",
  webDir: "dist",
  server: {
    // Host LAN diakses lewat HTTP polos dari jaringan lokal.
    cleartext: true,
  },
  android: {
    allowMixedContent: true,
  },
};

export default config;
