// What the pages for invoices show, to members only.
const invoices = [
  { number: '2024-1', date: '2024-03-02', total: '49.00 EUR' },
  { number: '2024-2', date: '2024-11-18', total: '120.50 EUR' },
  { number: '2025-1', date: '2025-01-09', total: '18.00 EUR' },
  { number: '2025-2', date: '2025-06-30', total: '1,250.00 EUR' },
  { number: '2025-3', date: '2025-12-01', total: '67.50 EUR' },
];
// Only a practice page: a real site checks this on its server.
const isMember = /(?:^|; )member=/.test(document.cookie);
if (!isMember) location.replace('login.html');
