/** @type {import('tailwindcss').Config} */
export default {
  content: [
    "./index.html",
    "./src/**/*.{js,ts,jsx,tsx}",
  ],
  darkMode: 'class',
  theme: {
    extend: {
      colors: {
        bg: {
          base: '#120E0B',
          surface: '#1A1411',
          card: '#221A16',
          hover: '#2A211D',
          elevated: '#332822',
        },
        border: {
          subtle: 'rgba(212, 175, 55, 0.08)',
          muted: 'rgba(212, 175, 55, 0.15)',
          accent: 'rgba(212, 175, 55, 0.4)',
        },
        accent: {
          primary: '#D4AF37',
          secondary: '#A37A57',
          success: '#7CA064',
          error: '#B23A48',
          info: '#5B7C99',
          amber: '#C5A059',
        },
        fg: {
          primary: '#EBE2D5',
          secondary: '#B5A99C',
          muted: '#8A7E73',
          dim: '#5E544A',
        }
      },
      fontFamily: {
        mono: ['"JetBrains Mono"', '"Fira Code"', '"Cascadia Code"', 'Consolas', 'monospace'],
        sans: ['"Inter"', 'system-ui', '-apple-system', 'BlinkMacSystemFont', 'sans-serif'],
      },
      boxShadow: {
        'glow-subtle': '0 0 20px -5px rgba(212, 175, 55, 0.15)',
        'pane-active': '0 0 0 1px #D4AF37, 0 8px 24px -6px rgba(0, 0, 0, 0.8)',
        'pane-inactive': '0 0 0 1px rgba(212, 175, 55, 0.08)',
        'modal': '0 24px 48px -12px rgba(0, 0, 0, 0.95), 0 0 0 1px rgba(212, 175, 55, 0.15)',
      },
      animation: {
        'fade-in': 'fadeIn 0.15s cubic-bezier(0.16, 1, 0.3, 1)',
        'slide-up': 'slideUp 0.2s cubic-bezier(0.16, 1, 0.3, 1)',
        'slide-left': 'slideLeft 0.25s cubic-bezier(0.16, 1, 0.3, 1)',
        'slide-right': 'slideRight 0.25s cubic-bezier(0.16, 1, 0.3, 1)',
        'scale-in': 'scaleIn 0.15s cubic-bezier(0.16, 1, 0.3, 1)',
        'gold-pulse': 'goldPulse 2s ease-in-out infinite',
      },
      keyframes: {
        fadeIn: {
          '0%': { opacity: '0' },
          '100%': { opacity: '1' },
        },
        slideUp: {
          '0%': { opacity: '0', transform: 'translateY(6px) scale(0.99)' },
          '100%': { opacity: '1', transform: 'translateY(0) scale(1)' },
        },
        slideLeft: {
          '0%': { transform: 'translateX(100%)' },
          '100%': { transform: 'translateX(0)' },
        },
        slideRight: {
          '0%': { transform: 'translateX(-100%)' },
          '100%': { transform: 'translateX(0)' },
        },
        scaleIn: {
          '0%': { opacity: '0', transform: 'scale(0.96)' },
          '100%': { opacity: '1', transform: 'scale(1)' },
        },
        goldPulse: {
          '0%, 100%': { boxShadow: '0 0 0 0 rgba(212, 175, 55, 0.2)' },
          '50%': { boxShadow: '0 0 12px 4px rgba(212, 175, 55, 0.15)' },
        },
      }
    },
  },
  plugins: [],
}
