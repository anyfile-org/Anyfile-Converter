import { useEffect } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import { CheckCircle, X } from 'lucide-react';
import { useJobStore } from '../../stores/jobStore';
import { BUILTIN_TOOLS } from '../../services/tools';

const TOOL_NAME_BY_ID = new Map(BUILTIN_TOOLS.map((tool) => [tool.id, tool.name]));

export default function JobCompletionToast() {
  const navigate = useNavigate();
  const location = useLocation();
  const lastCompletedJob = useJobStore((state) => state.lastCompletedJob);
  const dismissCompletedNotice = useJobStore((state) => state.dismissCompletedNotice);

  useEffect(() => {
    if (!lastCompletedJob) return;
    const timer = window.setTimeout(() => {
      dismissCompletedNotice();
    }, 4000);
    return () => window.clearTimeout(timer);
  }, [lastCompletedJob, dismissCompletedNotice]);

  if (!lastCompletedJob || location.pathname === '/jobs') {
    return null;
  }

  const toolLabel =
    (lastCompletedJob.toolId && TOOL_NAME_BY_ID.get(lastCompletedJob.toolId)) || 'Job';

  const handleOpenResult = () => {
    dismissCompletedNotice();
    navigate('/jobs');
  };

  return (
    <div className="toast-banner" role="status" aria-live="polite">
      <CheckCircle size={18} className="toast-icon" />
      <span className="toast-message">{toolLabel} complete!</span>
      <button type="button" className="toast-action" onClick={handleOpenResult}>
        Open Result
      </button>
      <button
        type="button"
        className="toast-close"
        onClick={dismissCompletedNotice}
        aria-label="Dismiss notification"
      >
        <X size={15} />
      </button>
    </div>
  );
}
