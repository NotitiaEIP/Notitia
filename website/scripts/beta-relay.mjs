// While the site is being written, stands in for the service that will send the e-mails: it checks the answers the same
// way and shows the message at /_beta instead of sending it. Never part of the built site.
const EXAMPLE = { email: "lea@exemple.fr", job: "Cadre de santé", devices: ["Android", "Windows"] };

export function betaRelay() {
  let last;
  return {
    name: "beta-relay",
    apply: "serve",
    configureServer(server) {
      const load = (path) => server.ssrLoadModule(path);
      server.middlewares.use("/_beta", async (request, response, next) => {
        try {
          const { readSignup, isTrapped } = await load("/src/beta/signup.ts");
          const { signupEmail } = await load("/src/beta/email.ts");
          const { betaDataUntil } = await load("/src/site.ts");
          if (request.method === "POST") {
            const chunks = [];
            for await (const chunk of request) chunks.push(chunk);
            const form = await new Response(Buffer.concat(chunks), {
              headers: { "content-type": request.headers["content-type"] ?? "" },
            }).formData();
            const { signup } = readSignup(form);
            if (signup && !isTrapped(form)) last = signupEmail(signup, new Date(), betaDataUntil);
            response.statusCode = signup ? 204 : 400;
            response.end();
            return;
          }
          const email = last ?? signupEmail(EXAMPLE, new Date(), betaDataUntil);
          const plain = request.url?.includes("texte");
          response.setHeader("content-type", `text/${plain ? "plain" : "html"}; charset=utf-8`);
          response.end(plain ? `${email.subject}\n\n${email.text}` : email.html);
        } catch (error) {
          next(error);
        }
      });
    },
  };
}
