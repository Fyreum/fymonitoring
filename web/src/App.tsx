import { useEffect, useState } from "react";

import { AccountMenu } from "./components/AccountMenu";
import { BottomNav, TopNav } from "./components/Navigation";
import { Card } from "./components/ui";
import { useSession } from "./data/basecamp";
import { ActiveAlertsProvider } from "./data/useAlerts";
import { AlertsPage } from "./pages/Alerts";
import type { Range } from "./data/ranges";
import { Overview } from "./pages/Overview";
import { ScoutDetailPage } from "./pages/ScoutDetail";
import { ScoutsPage } from "./pages/Scouts";
import { SettingsPage } from "./pages/Settings";
import { SignInPage } from "./pages/SignIn";
import { Link, paths, useRoute } from "./router";

export function App() {
  const { session, mode, signedIn, signOut } = useSession();
  const route = useRoute();
  // Der Zeitraum bleibt beim Wechsel zwischen Übersicht und Detailseite erhalten.
  const [range, setRange] = useState<Range>("1h");

  const signedOut = session.kind === "signedOut";
  useEffect(() => {
    if (signedOut) document.title = "Anmelden · FyMonitoring";
    else if (route.page === "scouts") document.title = "Scouts · FyMonitoring";
    else if (route.page === "settings") document.title = "Einstellungen · FyMonitoring";
    else if (route.page === "alerts") document.title = "Alarme · FyMonitoring";
    else if (route.page !== "scout") document.title = "FyMonitoring";
  }, [route.page, signedOut]);

  // Bis klar ist, ob eine Sitzung besteht, nichts zeigen – sonst blitzt die Übersicht vor der
  // Anmeldung auf. Das dauert nur eine Anfrage.
  if (session.kind === "loading") return null;

  // Die URL bleibt erhalten: Nach der Anmeldung geht es auf derselben Seite weiter.
  if (session.kind === "signedOut") {
    return (
      <SignInPage
        setupRequired={session.setupRequired}
        reason={session.reason}
        onSignedIn={signedIn}
      />
    );
  }

  return (
    <ActiveAlertsProvider mode={mode}>
      <div className="min-h-dvh pb-28 md:pb-12">
        <TopNav
          account={
            session.kind === "live" && <AccountMenu user={session.user} onSignOut={signOut} />
          }
        />
        <main className="mx-auto flex max-w-[1440px] flex-col gap-3 px-4 pt-6 sm:gap-4 sm:px-6 sm:pt-8 lg:px-8">
          {route.page === "overview" && (
            <Overview mode={mode} range={range} onRangeChange={setRange} />
          )}
          {route.page === "scouts" && <ScoutsPage mode={mode} />}
          {route.page === "alerts" && <AlertsPage mode={mode} />}
          {route.page === "settings" && (
            <SettingsPage
              mode={mode}
              user={session.kind === "live" ? session.user : null}
              onSignOut={signOut}
            />
          )}
          {route.page === "scout" && (
            <ScoutDetailPage
              key={route.id}
              mode={mode}
              id={route.id}
              range={range}
              onRangeChange={setRange}
            />
          )}
          {route.page === "notFound" && (
            <Card className="flex flex-col items-start gap-2">
              <h1 className="text-[17px] font-semibold">Seite nicht gefunden</h1>
              <Link to={paths.overview()} className="text-sm text-link hover:underline">
                Zur Übersicht
              </Link>
            </Card>
          )}
        </main>
        <BottomNav />
      </div>
    </ActiveAlertsProvider>
  );
}
