import { useEffect, useState } from "react";

import { BottomNav, TopNav } from "./components/Navigation";
import { Card } from "./components/ui";
import { useBasecamp } from "./data/basecamp";
import type { Range } from "./data/ranges";
import { Overview } from "./pages/Overview";
import { ScoutDetailPage } from "./pages/ScoutDetail";
import { Link, paths, useRoute } from "./router";

export function App() {
  const mode = useBasecamp();
  const route = useRoute();
  // Der Zeitraum bleibt beim Wechsel zwischen Übersicht und Detailseite erhalten.
  const [range, setRange] = useState<Range>("1h");

  useEffect(() => {
    if (route.page !== "scout") document.title = "FyMonitoring";
  }, [route.page]);

  return (
    <div className="min-h-dvh pb-28 md:pb-12">
      <TopNav />
      <main className="mx-auto flex max-w-[1440px] flex-col gap-3 px-4 pt-6 sm:gap-4 sm:px-6 sm:pt-8 lg:px-8">
        {route.page === "overview" && (
          <Overview mode={mode} range={range} onRangeChange={setRange} />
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
  );
}
