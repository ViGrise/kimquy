import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { connect } from './api/client';
import { ClientProvider } from './api/context';
import { App } from './app';
import './index.css';

const root = document.getElementById('root');
if (root) {
  connect().then(
    (client) =>
      createRoot(root).render(
        <StrictMode>
          <ClientProvider client={client}>
            <App />
          </ClientProvider>
        </StrictMode>,
      ),
    (error: Error) => {
      root.textContent = `Kimquy could not start: ${error.message}`;
    },
  );
}
