import { useEffect, useState } from "react";

import { AppShell } from "./components/AppShell";
import { Card } from "./components/ui";
import { useSession } from "./data/basecamp";
import { FleetProvider } from "./data/fleetContext";
import type { Range } from "./data/ranges";
import { ActiveAlertsProvider } from "./data/useAlerts";
import { Overview } from "./pages/Overview";
import { ScoutDetailPage } from "./pages/ScoutDetail";
import { ScoutsPage } from "./pages/Scouts";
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
    <FleetProvider mode={mode}>
      <ActiveAlertsProvider mode={mode}>
        <AppShell
          mode={mode}
          user={session.kind === "live" ? session.user : null}
          onSignOut={signOut}
        >
          {route.page === "overview" && (
            <Overview mode={mode} range={range} onRangeChange={setRange} />
          )}
          {route.page === "scouts" && <ScoutsPage />}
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
        </AppShell>
      </ActiveAlertsProvider>
    </FleetProvider>
  );
}
