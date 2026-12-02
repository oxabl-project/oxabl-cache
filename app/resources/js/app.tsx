import '../css/app.css';
import { createInertiaApp, router } from '@inertiajs/react';
import AppLayout from './parts/AppLayout';

void createInertiaApp({
    progress: false,
    layout: () => AppLayout,
});

if (import.meta.env.DEV && typeof document !== 'undefined') {
    document.addEventListener('laravel:restarted', (event) => {
        event.preventDefault();
        router.reload();
    });
}
