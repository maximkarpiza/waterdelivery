import React, { useEffect, useState } from "react";
import { api, isAndroidRuntime, isTauri } from "./api";
import { AccountLoading, AuthScreen, SplashScreen } from "./Auth";
import { DesktopApp } from "./desktop/DesktopApp";
import { MobileApp } from "./mobile/MobileApp";
import { ConfirmHost, ToastHost } from "./ui";
import { useStore } from "./store";

export default function App() {
  const st = useStore();
  const [android, setAndroid] = useState<boolean>(() => isAndroidRuntime());

  useEffect(() => {
    setAndroid(isAndroidRuntime());
    if (isTauri()) {
      void api<{ platform?: string }>("app_info")
        .then((info) => {
          if (info?.platform === "android") setAndroid(true);
        })
        .catch(() => undefined);
    }
  }, []);

  let content: React.ReactNode;
  if (!st.stateLoaded) {
    content = <SplashScreen />;
  } else if (!st.state.hasToken) {
    content = <AuthScreen />;
  } else if (!st.me?.id) {
    content = <AccountLoading onRetry={() => void st.refresh(true)} />;
  } else if (android) {
    content = <MobileApp />;
  } else {
    content = <DesktopApp />;
  }

  return (
    <>
      {content}
      <ToastHost text={st.toastMsg} />
      <ConfirmHost req={st.confirmReq} onResolve={st.resolveConfirm} />
    </>
  );
}
