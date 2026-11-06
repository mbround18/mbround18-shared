import { useEffect, useState } from "react";

export default function Home() {
  const [message, setMessage] = useState<string>("…");
  useEffect(() => {
    fetch("/api/hello?name=web")
      .then((r) => r.json() as Promise<{ message: string }>)
      .then((body) => setMessage(body.message))
      .catch(() => setMessage("the API is not reachable"));
  }, []);
  return (
    <main>
      <h1>Roanoke</h1>
      <p>{message}</p>
    </main>
  );
}
