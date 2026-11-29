// "Start a Conversation" form. Validation is pure and unit tested.

export const TOPICS = ['platform', 'consulting', 'solutions', 'broadcast', 'other'];

export function validateInquiry(v) {
  const errors = [];
  const name = (v.name ?? '').trim();
  const email = (v.email ?? '').trim();
  const message = (v.message ?? '').trim();
  if (name.length < 2 || name.length > 120) errors.push('Please enter your name.');
  if (!/^[^\s@]+@[^\s@]+\.[^\s@]{2,}$/.test(email) || email.length > 254) errors.push('Please enter a valid business email.');
  if (message.length < 10) errors.push('Please tell us a little more about the decision (at least 10 characters).');
  if (message.length > 4000) errors.push('Please keep the message under 4,000 characters.');
  if ((v.company ?? '').length > 160 || (v.role ?? '').length > 120) errors.push('Company or role is too long.');
  if (!TOPICS.includes(v.topic)) errors.push('Please choose a topic.');
  if (!v.consent) errors.push('Please agree to the privacy notice so we can respond.');
  return errors;
}

export function toPayload(v) {
  return {
    name: v.name.trim(),
    email: v.email.trim(),
    company: (v.company ?? '').trim(),
    role: (v.role ?? '').trim(),
    topic: v.topic,
    message: v.message.trim(),
    website: v.website ?? '',
  };
}

function boot() {
  const form = document.getElementById('contact-form');
  if (!form) return;
  const status = document.getElementById('form-status');
  const api = (window.FLUXORYN_CONFIG?.apiBaseUrl || '').replace(/\/+$/, '');
  const topic = new URLSearchParams(location.search).get('topic');
  if (topic && TOPICS.includes(topic)) form.topic.value = topic;

  form.addEventListener('submit', async (ev) => {
    ev.preventDefault();
    const values = {
      name: form.name.value,
      email: form.email.value,
      company: form.company.value,
      role: form.role.value,
      topic: form.topic.value,
      message: form.message.value,
      website: form.website.value,
      consent: form.consent.checked,
    };
    const errors = validateInquiry(values);
    status.className = 'form-status';
    if (errors.length) {
      status.classList.add('error');
      status.textContent = errors.join('\n');
      return;
    }
    const button = form.querySelector('button[type="submit"]');
    button.disabled = true;
    status.textContent = 'Sending…';
    try {
      const res = await fetch(`${api}/api/inquiries`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', Accept: 'application/json' },
        body: JSON.stringify(toPayload(values)),
      });
      if (!res.ok) {
        const data = await res.json().catch(() => null);
        const details = data?.error?.details?.length ? `\n${data.error.details.join('\n')}` : '';
        throw new Error((data?.error?.message ?? `Request failed (${res.status})`) + details);
      }
      form.reset();
      status.classList.add('ok');
      status.textContent = 'Thank you. Your message has reached us, and we will respond personally.';
    } catch (e) {
      status.classList.add('error');
      status.textContent = e.message?.startsWith('Request') || e.message?.includes('\n') || e.message?.length < 200
        ? `We could not send your message: ${e.message}`
        : 'We could not send your message. Please try again shortly.';
    } finally {
      button.disabled = false;
    }
  });
}

if (typeof document !== 'undefined') boot();
